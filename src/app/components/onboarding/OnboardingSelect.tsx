import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown } from "lucide-react";

export interface OnboardingSelectOption {
  value: string;
  label: string;
}

interface OnboardingSelectProps {
  /** Id of the visible label that names this control. */
  labelId: string;
  value: string;
  options: OnboardingSelectOption[];
  onChange: (value: string) => void;
  disabled?: boolean;
  icon?: ReactNode;
}

const GAP = 6;
const EDGE = 12;
const MAX_MENU_H = 300;

type MenuBox = {
  left: number;
  width: number;
  maxHeight: number;
  top?: number;
  bottom?: number;
};

/**
 * Setup's single-choice picker: a large trigger and a floating listbox in
 * place of the platform's native `<select>` menu. Keyboard follows the
 * WAI-ARIA select-only combobox pattern (arrows, Home/End, Enter, Escape,
 * type-to-find).
 */
export function OnboardingSelect({
  labelId,
  value,
  options,
  onChange,
  disabled = false,
  icon,
}: OnboardingSelectProps) {
  const listId = useId();
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const typeahead = useRef({ text: "", at: 0 });
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [box, setBox] = useState<MenuBox | null>(null);
  const selectedIndex = Math.max(
    0,
    options.findIndex((option) => option.value === value),
  );
  const selected = options[selectedIndex];

  const place = useCallback(() => {
    const trigger = triggerRef.current;
    if (!trigger) return;
    const rect = trigger.getBoundingClientRect();
    const below = window.innerHeight - rect.bottom - GAP - EDGE;
    const above = rect.top - GAP - EDGE;
    const flipUp = below < 160 && above > below;
    setBox({
      left: rect.left,
      width: rect.width,
      maxHeight: Math.min(MAX_MENU_H, flipUp ? above : below),
      ...(flipUp
        ? { bottom: window.innerHeight - rect.top + GAP }
        : { top: rect.bottom + GAP }),
    });
  }, []);

  useLayoutEffect(() => {
    if (open) place();
  }, [open, place]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        !triggerRef.current?.contains(target) &&
        !listRef.current?.contains(target)
      ) {
        setOpen(false);
      }
    };
    const onReflow = (event: Event) => {
      if (event.target !== listRef.current) place();
    };
    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("scroll", onReflow, true);
    window.addEventListener("resize", onReflow);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("scroll", onReflow, true);
      window.removeEventListener("resize", onReflow);
    };
  }, [open, place]);

  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  // Keep the highlighted option in view while moving through a long list.
  useEffect(() => {
    if (!open) return;
    listRef.current
      ?.querySelector<HTMLElement>(`[data-index="${active}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [active, open, box]);

  const openMenu = () => {
    if (disabled || options.length === 0) return;
    setActive(selectedIndex);
    setOpen(true);
  };

  const choose = (index: number) => {
    const option = options[index];
    setOpen(false);
    triggerRef.current?.focus();
    if (option && option.value !== value) onChange(option.value);
  };

  const findByTyping = (key: string) => {
    const now = Date.now();
    const state = typeahead.current;
    state.text = now - state.at > 600 ? key : state.text + key;
    state.at = now;
    const query = state.text.toLowerCase();
    const start = open ? active : selectedIndex;
    for (let step = 1; step <= options.length; step += 1) {
      const index = (start + step) % options.length;
      if (options[index].label.toLowerCase().startsWith(query)) return index;
    }
    return -1;
  };

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;
    const last = options.length - 1;
    switch (event.key) {
      case "ArrowDown":
      case "ArrowUp": {
        event.preventDefault();
        if (!open) return openMenu();
        const step = event.key === "ArrowDown" ? 1 : -1;
        setActive((current) => Math.min(last, Math.max(0, current + step)));
        return;
      }
      case "Home":
      case "End":
        if (!open) return;
        event.preventDefault();
        setActive(event.key === "Home" ? 0 : last);
        return;
      case "Enter":
      case " ":
        event.preventDefault();
        if (open) choose(active);
        else openMenu();
        return;
      case "Escape":
        if (!open) return;
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
        return;
      case "Tab":
        if (open) setOpen(false);
        return;
      default:
        if (event.key.length !== 1 || event.ctrlKey || event.metaKey) return;
        {
          const index = findByTyping(event.key);
          if (index < 0) return;
          if (open) setActive(index);
          else if (options[index].value !== value) {
            onChange(options[index].value);
          }
        }
    }
  };

  const menuStyle: CSSProperties | undefined = box
    ? {
        left: box.left,
        width: box.width,
        maxHeight: box.maxHeight,
        top: box.top,
        bottom: box.bottom,
      }
    : undefined;
  const portalHost =
    (triggerRef.current?.closest(".onboarding-shell") as HTMLElement | null) ??
    document.body;

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        role="combobox"
        className="onboarding-select-trigger"
        aria-labelledby={labelId}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={open ? `${listId}-${active}` : undefined}
        data-open={open || undefined}
        disabled={disabled}
        onClick={() => (open ? setOpen(false) : openMenu())}
        onKeyDown={onKeyDown}
      >
        {icon && <span className="onboarding-select-icon">{icon}</span>}
        <span className="onboarding-select-value">{selected?.label}</span>
        <ChevronDown className="onboarding-select-chevron" aria-hidden="true" />
      </button>
      {open &&
        box &&
        createPortal(
          <ul
            ref={listRef}
            id={listId}
            role="listbox"
            aria-labelledby={labelId}
            className="onboarding-select-menu"
            data-placement={box.bottom !== undefined ? "top" : "bottom"}
            style={menuStyle}
          >
            {options.map((option, index) => {
              const isSelected = option.value === value;
              return (
                <li
                  key={`${index}-${option.value}`}
                  id={`${listId}-${index}`}
                  role="option"
                  aria-selected={isSelected}
                  data-index={index}
                  data-active={index === active || undefined}
                  className="onboarding-select-option"
                  onPointerMove={() => setActive(index)}
                  onPointerDown={(event) => event.preventDefault()}
                  onClick={() => choose(index)}
                >
                  <span>{option.label}</span>
                  {isSelected && <Check aria-hidden="true" />}
                </li>
              );
            })}
          </ul>,
          portalHost,
        )}
    </>
  );
}
