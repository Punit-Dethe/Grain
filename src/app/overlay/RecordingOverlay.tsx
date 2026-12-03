import { type UnlistenFn } from "@tauri-apps/api/event";
import { ArrowRight, Clipboard } from "lucide-react";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  commands,
  events,
  type ClipboardOffer,
  type DictionarySuggestion,
  type OverlayPresentation,
  type StreamTextEvent,
} from "@/bindings";
import grainPillMark from "@/branding/grain-pill-mark.png";
import { CaptureWaveform } from "./CaptureWaveform";
import { useTranslation } from "react-i18next";
import i18n from "@/i18n";
import { getLanguageDirection } from "@/lib/utils/rtl";

const empty: OverlayPresentation = {
  visible: false,
  state: "recording",
  ready: false,
  session_id: 0,
  prompt_recording: false,
  app_icon_enabled: true,
  icon: null,
  notice: null,
  dictionary: null,
  clipboard_offer: null,
  committed: "",
  tentative: "",
  working: false,
  work_kind: "transcribing",
};

// Fallback when the webview skips transitionend. Handy hides the native window
// 300 ms after hide-overlay, leaving room for the 165 ms CSS exit.
const NOTICE_EXIT_TIMEOUT_MS = 220;

type OverlayNotice = (
  | { kind: "status"; label: string }
  | { kind: "clipboard"; offer: ClipboardOffer }
) & { leaving: boolean };

// 12-dot rounded-plus matrix (rows: 2, 4, 4, 2) centered in an 18x18 viewBox.
// Each dot carries a diagonal wave index (col + row - 1) for smooth shimmer.
const DOT_MATRIX: ReadonlyArray<{ cx: number; cy: number; wave: number }> = [
  // Row 0: 2 dots
  { cx: 7.1, cy: 3.3, wave: 0 },
  { cx: 10.9, cy: 3.3, wave: 1 },
  // Row 1: 4 dots
  { cx: 3.3, cy: 7.1, wave: 0 },
  { cx: 7.1, cy: 7.1, wave: 1 },
  { cx: 10.9, cy: 7.1, wave: 2 },
  { cx: 14.7, cy: 7.1, wave: 3 },
  // Row 2: 4 dots
  { cx: 3.3, cy: 10.9, wave: 1 },
  { cx: 7.1, cy: 10.9, wave: 2 },
  { cx: 10.9, cy: 10.9, wave: 3 },
  { cx: 14.7, cy: 10.9, wave: 4 },
  // Row 3: 2 dots
  { cx: 7.1, cy: 14.7, wave: 3 },
  { cx: 10.9, cy: 14.7, wave: 4 },
];

/** Dynamic 2-4-4-2 dot-matrix indicator replacing the static fallback dot. */
function GrainDotMatrix({ ready }: { ready: boolean }) {
  return (
    <svg
      className={`sdot-matrix ${ready ? "ready" : "arming"}`}
      viewBox="0 0 18 18"
      fill="none"
      aria-hidden="true"
    >
      {DOT_MATRIX.map((dot, index) => (
        <circle
          key={index}
          cx={dot.cx}
          cy={dot.cy}
          r={1.15}
          fill="currentColor"
          style={{ animationDelay: `${dot.wave * 115}ms` }}
        />
      ))}
    </svg>
  );
}

function DictionaryOffer({ suggestion }: { suggestion: DictionarySuggestion }) {
  const { t } = useTranslation();
  return (
    <ConfirmationOffer
      expiresAt={suggestion.expires_at_ms}
      title={t("dictionarySuggestion.title")}
      accept={t("dictionarySuggestion.accept")}
      decline={t("dictionarySuggestion.dismiss")}
      error={t("dictionarySuggestion.error")}
      resolve={(save) =>
        commands.resolveDictionarySuggestion(suggestion.id, save)
      }
    >
      <div className="grain-dictionary-change" dir="ltr">
        <del dir="auto" title={suggestion.original}>
          {suggestion.original}
        </del>
        <ArrowRight size={14} aria-hidden="true" />
        <strong dir="auto" title={suggestion.corrected}>
          {suggestion.corrected}
        </strong>
      </div>
    </ConfirmationOffer>
  );
}

function ConfirmationOffer({
  expiresAt,
  title,
  accept,
  decline,
  error,
  resolve,
  children,
  leaving = false,
}: {
  expiresAt: number | null;
  title: string;
  accept: string;
  decline: string;
  error: string;
  resolve: (accept: boolean) => Promise<{ status: "ok" | "error" }>;
  children?: ReactNode;
  leaving?: boolean;
}) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [countdownMs] = useState(() =>
    Math.max(0, (expiresAt ?? 0) - Date.now()),
  );

  const decide = async (accept: boolean) => {
    setBusy(true);
    try {
      const result = await resolve(accept);
      if (result.status === "ok") return;
    } catch {
      // Keep the offer available for a retry if the command could not finish.
    }
    setBusy(false);
    setFailed(true);
  };

  return (
    <section
      className="grain-confirmation-offer"
      aria-labelledby="confirmation-offer-title"
      aria-busy={busy || undefined}
    >
      <h2 id="confirmation-offer-title" role="status">
        {failed || expiresAt === null ? error : title}
      </h2>
      {children}
      <div className="grain-confirmation-actions">
        <button
          type="button"
          disabled={busy || leaving}
          onClick={() => void decide(true)}
        >
          {accept}
        </button>
        <button
          type="button"
          disabled={busy || leaving}
          onClick={() => void decide(false)}
        >
          {decline}
        </button>
      </div>
      {expiresAt !== null && (
        <div
          className="grain-confirmation-countdown"
          style={{ animationDuration: `${countdownMs}ms` }}
          aria-hidden="true"
        />
      )}
    </section>
  );
}

export function RecordingOverlay() {
  const { t } = useTranslation();
  const [presentation, setPresentation] = useState(empty);
  const [notice, setNotice] = useState<OverlayNotice | null>(null);
  const [position, setPosition] = useState("bottom");
  const [hideCompactClose, setHideCompactClose] = useState(false);
  const [text, setText] = useState<StreamTextEvent>({
    committed: "",
    tentative: "",
  });
  const [working, setWorking] = useState(false);
  const [modelLoading, setModelLoading] = useState(false);
  const [slowModelLoad, setSlowModelLoad] = useState(false);
  const loadStarted = useRef(0);
  const [kind, setKind] = useState("transcribing");
  const [elapsed, setElapsed] = useState(0);
  const [session, setSession] = useState(0);
  const cap = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const [overflowing, setOverflowing] = useState(false);
  const workRow = useRef<HTMLDivElement>(null);
  const workText = useRef<HTMLSpanElement>(null);
  const hasText = text.committed.length > 0 || text.tentative.length > 0;

  useEffect(() => {
    let disposed = false;
    let revision = 0;
    let loadRevision = 0;
    let acceptsLiveText = false;
    const updated = {
      position: false,
      theme: false,
      close: false,
    };
    const releases: UnlistenFn[] = [];
    const dismissNotice = (replaced = false) => {
      setNotice((current) => {
        if (!current || (replaced && current.kind === "clipboard")) return null;
        return current.leaving ? current : { ...current, leaving: true };
      });
    };
    const register = async (promise: Promise<UnlistenFn>) => {
      const fn = await promise;
      if (disposed) fn();
      else releases.push(fn);
    };
    const reset = () => {
      setText({ committed: "", tentative: "" });
      setWorking(false);
      setKind("transcribing");
      setElapsed(0);
      setSession((value) => value + 1);
      pinned.current = true;
      setOverflowing(false);
    };
    const initialize = async () => {
      const apply = (value: OverlayPresentation) => {
        acceptsLiveText = value.visible && value.state === "streaming";
        setPresentation(value);
        if (value.visible && value.clipboard_offer) {
          setNotice({
            kind: "clipboard",
            offer: value.clipboard_offer,
            leaving: false,
          });
        } else if (value.visible && value.notice) {
          setNotice({ kind: "status", label: value.notice, leaving: false });
        } else {
          dismissNotice(value.visible);
        }
        setText({ committed: value.committed, tentative: value.tentative });
        setWorking(value.working);
        setKind(value.work_kind || "transcribing");
      };
      const registrations = await Promise.allSettled([
        register(
          events.grainOverlayContext.listen(({ payload }) => {
            if (disposed) return;
            revision++;
            apply(payload);
          }),
        ),
        register(
          events.showOverlay.listen(({ payload }) => {
            if (disposed) return;
            acceptsLiveText = payload === "streaming";
            revision++;
            if (payload === "recording" || payload === "streaming") {
              setNotice(null);
              reset();
            }
            setPresentation((value) => ({
              ...value,
              visible: true,
              state: payload,
              ready:
                payload === "recording" || payload === "streaming"
                  ? false
                  : value.ready,
              prompt_recording:
                payload === "recording" || payload === "streaming"
                  ? false
                  : value.prompt_recording,
            }));
          }),
        ),
        register(
          events.hideOverlay.listen(() => {
            if (disposed) return;
            acceptsLiveText = false;
            revision++;
            dismissNotice();
            setPresentation((value) => ({
              ...value,
              visible: false,
              ready: false,
              prompt_recording: false,
            }));
            setText({ committed: "", tentative: "" });
            setWorking(false);
            setElapsed(0);
          }),
        ),
        register(
          events.recordingReady.listen(() => {
            if (disposed) return;
            revision++;
            setElapsed(0);
            setPresentation((value) => ({ ...value, ready: true }));
          }),
        ),
        register(
          events.modelStateChanged.listen(({ payload }) => {
            if (disposed) return;
            if (payload.event_type === "loading_started") {
              loadRevision++;
              loadStarted.current = Date.now();
              setModelLoading(true);
            } else if (
              payload.event_type === "loading_completed" ||
              payload.event_type === "loading_failed"
            ) {
              loadRevision++;
              setModelLoading(false);
            }
          }),
        ),
        register(
          events.streamTextEvent.listen(({ payload }) => {
            if (!disposed && acceptsLiveText) {
              revision++;
              setText(payload);
            }
          }),
        ),
        register(
          events.streamPhaseEvent.listen(({ payload }) => {
            if (!disposed && acceptsLiveText) {
              revision++;
              setWorking(payload.phase === "working");
              if (payload.kind) setKind(payload.kind);
            }
          }),
        ),
        register(
          events.themeChanged.listen(({ payload }) => {
            if (!disposed) {
              updated.theme = true;
              document.documentElement.dataset.theme = payload.resolved;
            }
          }),
        ),
        register(
          events.grainOverlayPosition.listen(({ payload }) => {
            if (!disposed) {
              updated.position = true;
              setPosition(payload);
            }
          }),
        ),
        register(
          events.grainOverlayCompactCloseHidden.listen(({ payload }) => {
            if (!disposed) {
              updated.close = true;
              setHideCompactClose(payload);
            }
          }),
        ),
      ]);
      for (const result of registrations)
        if (result.status === "rejected")
          console.error("Overlay listener registration failed", result.reason);
      const before = revision;
      const snapshot = await commands.overlaySnapshot();
      if (disposed) return;
      if (!updated.position) setPosition(snapshot.position);
      if (!updated.close) setHideCompactClose(snapshot.pill_hide_close_button);
      if (!updated.theme)
        document.documentElement.dataset.theme = snapshot.theme.resolved;
      if (before === revision) apply(snapshot.presentation);
      const beforeLoad = loadRevision;
      const status = await commands.getModelLoadStatus();
      if (!disposed && beforeLoad === loadRevision && status.status === "ok") {
        if (status.data.is_loading && !loadStarted.current)
          loadStarted.current = Date.now();
        setModelLoading(status.data.is_loading);
      }
    };
    void initialize().catch(console.error);
    return () => {
      disposed = true;
      releases.forEach((fn) => fn());
    };
  }, []);

  const leavingNotice = notice?.leaving ? notice : null;
  const noticeVisible = notice !== null;
  useEffect(() => {
    if (!leavingNotice) return;
    const timer = setTimeout(
      () =>
        setNotice((current) => (current === leavingNotice ? null : current)),
      NOTICE_EXIT_TIMEOUT_MS,
    );
    return () => clearTimeout(timer);
  }, [leavingNotice]);

  useEffect(() => {
    setSlowModelLoad(false);
    if (
      !modelLoading ||
      !presentation.visible ||
      presentation.state !== "streaming"
    )
      return;
    const timer = setTimeout(
      () => setSlowModelLoad(true),
      Math.max(0, 2000 - (Date.now() - loadStarted.current)),
    );
    return () => clearTimeout(timer);
  }, [modelLoading, presentation.visible, presentation.state]);

  useEffect(() => {
    if (
      !presentation.visible ||
      !presentation.ready ||
      presentation.state !== "streaming"
    )
      return;
    const timer = setInterval(() => setElapsed((value) => value + 1), 1000);
    return () => clearInterval(timer);
  }, [presentation.visible, presentation.ready, presentation.state]);

  useLayoutEffect(() => {
    const element = cap.current;
    if (!element) return;
    const update = () => {
      setOverflowing(element.scrollHeight > element.clientHeight + 1);
      if (pinned.current) element.scrollTop = element.scrollHeight;
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, [text, presentation.visible, noticeVisible, session]);

  useLayoutEffect(() => {
    const row = workRow.current;
    const label = workText.current;
    const card = row?.closest<HTMLElement>(".scard");
    if (!row || !label || !card || card.classList.contains("open")) return;
    // Measure intrinsic text, independent of the card's animated width. Keep
    // the same explicit gap as recording, including translated working labels.
    const update = () => {
      const style = getComputedStyle(row);
      const right = row.querySelector<HTMLElement>(".sbase-r");
      const width =
        label.offsetWidth +
        (row.firstElementChild as HTMLElement).offsetWidth +
        (right?.offsetWidth ?? 0) +
        (right ? 2 : 1) * parseFloat(style.columnGap) +
        parseFloat(style.paddingLeft) +
        parseFloat(style.paddingRight);
      card.style.setProperty("--ov-work-w", `${width}px`);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(label);
    return () => observer.disconnect();
  }, [
    presentation.visible,
    presentation.state,
    noticeVisible,
    working,
    kind,
    hasText,
    hideCompactClose,
    session,
    t,
  ]);

  if (!presentation.visible && !notice) return null;
  const showClose =
    !hideCompactClose || (presentation.state === "streaming" && hasText);
  const closeClass = showClose ? "" : "no-close";
  const promptClass = presentation.prompt_recording ? "prompt-recording" : "";
  const direction = getLanguageDirection(i18n.language);
  const handleScroll = () => {
    const element = cap.current;
    if (element)
      pinned.current =
        element.scrollHeight - element.scrollTop - element.clientHeight <= 16;
  };
  const cancelBtn = (
    <button
      className="sx"
      aria-label="cancel"
      onClick={() => void commands.overlayCancel()}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path
          d="M4 4 L12 12 M12 4 L4 12"
          stroke="currentColor"
          strokeWidth="1.6"
          strokeLinecap="round"
        />
      </svg>
    </button>
  );
  const listeningRow = (showTimer: boolean) => (
    <div className="sbase">
      {(presentation.app_icon_enabled || showTimer) && (
        <div className="sbase-l">
          {presentation.app_icon_enabled ? (
            <img src={presentation.icon ?? grainPillMark} alt="" />
          ) : (
            <GrainDotMatrix ready={presentation.ready} />
          )}
        </div>
      )}
      <CaptureWaveform ready={presentation.ready} session={session} />
      {showClose && (
        <div className="sbase-r">
          {showTimer && (
            <span className="stimer">
              {Math.floor(elapsed / 60)}:{String(elapsed % 60).padStart(2, "0")}
            </span>
          )}
          {cancelBtn}
        </div>
      )}
    </div>
  );
  const workingRow = (label: string) => (
    <div ref={workRow} className="sbase work-row">
      <div className="sbase-l">
        <span className="sspinner" />
      </div>
      <span className="swork-label">
        <span ref={workText}>{label}</span>
      </span>
      {showClose && <div className="sbase-r">{cancelBtn}</div>}
    </div>
  );

  if (
    presentation.visible &&
    presentation.dictionary &&
    notice?.kind !== "clipboard"
  ) {
    return (
      <div dir={direction} className={`ov-stage ${position}`}>
        {/* Appears like the other overlay cards: a short rise and scale-in. */}
        <div
          key={presentation.dictionary.id}
          className="grain-overlay-motion grain-copy-motion"
        >
          <DictionaryOffer suggestion={presentation.dictionary} />
        </div>
      </div>
    );
  }

  if (notice) {
    const offer = notice.kind === "clipboard" ? notice.offer : null;
    return (
      <div dir={direction} className={`ov-stage ${position}`}>
        <div
          key={offer?.id ?? "status"}
          className={`grain-overlay-motion ${offer ? "grain-copy-motion" : "grain-notice"}${notice.leaving ? " leaving" : ""}`}
          role={notice.kind === "status" ? "status" : undefined}
          aria-hidden={notice.leaving || undefined}
          onTransitionEnd={(event) => {
            if (
              notice.leaving &&
              event.target === event.currentTarget &&
              event.propertyName === "opacity"
            ) {
              setNotice((current) => (current === notice ? null : current));
            }
          }}
        >
          {offer && (
            <ConfirmationOffer
              expiresAt={offer.expires_at_ms}
              title={t("clipboardOffer.title")}
              accept={t("clipboardOffer.accept")}
              decline={t("clipboardOffer.decline")}
              error={t("clipboardOffer.error")}
              leaving={notice.leaving}
              resolve={(copy) => commands.resolveClipboardOffer(offer.id, copy)}
            />
          )}
          {notice.kind === "status" && (
            <>
              <span className="grain-notice-icon" aria-hidden="true">
                <Clipboard size={16} strokeWidth={1.6} />
              </span>
              <span dir="auto">{notice.label}</span>
            </>
          )}
        </div>
      </div>
    );
  }

  // Retain Handy-derived Live/Minimal states; Grain owns listening controls,
  // optional icon/close slots and capture tint.
  if (presentation.state === "streaming") {
    const open = hasText || slowModelLoad;
    const collapsed = working && !open;
    const iconClass =
      !presentation.app_icon_enabled && !open && !working ? "no-icon" : "";
    return (
      <div dir={direction} className={`ov-stage ${position}`}>
        <div
          key={session}
          className={`scard ${promptClass} ${closeClass} ${iconClass} ${open ? "open" : ""} ${collapsed ? "working" : ""}`}
        >
          <div className="stext">
            <div className="stext-clip">
              <div
                ref={cap}
                className={`stext-cap ${overflowing ? "overflowing" : ""}`}
                onScroll={handleScroll}
              >
                <p>
                  <span className="committed">
                    {text.committed ? text.committed + " " : ""}
                  </span>
                  <span className="tentative">{text.tentative}</span>
                  {slowModelLoad && !hasText && (
                    <span role="status">{t("handySync.loadingModel")}</span>
                  )}
                  {!working && !slowModelLoad && <span className="scaret" />}
                </p>
              </div>
            </div>
          </div>
          {working
            ? workingRow(
                kind === "polishing"
                  ? t("overlay.processing")
                  : modelLoading
                    ? t("handySync.loadingModel")
                    : t("overlay.transcribing"),
              )
            : listeningRow(open)}
        </div>
      </div>
    );
  }

  const busy =
    presentation.state === "transcribing" ||
    presentation.state === "processing";
  const workLabel =
    presentation.state === "processing"
      ? t("overlay.processing")
      : modelLoading
        ? t("handySync.loadingModel")
        : t("overlay.transcribing");
  const iconClass = !presentation.app_icon_enabled && !busy ? "no-icon" : "";
  return (
    <div dir={direction} className={`ov-stage ${position} ov-fade show`}>
      <div
        className={`scard compact ${promptClass} ${closeClass} ${iconClass} ${busy ? "cworking" : ""}`}
      >
        {busy ? workingRow(workLabel) : listeningRow(false)}
      </div>
    </div>
  );
}
