//! End-to-end stdio IPC lifecycle test for the `grain-overlay` worker binary.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use grain_overlay::protocol::{
    ClipboardOfferPayload, DictionaryOfferPayload, HostMessage, OverlayAction, OverlayEdge,
    OverlayStatePayload, OverlayStrings, WindowPlacement,
};

#[test]
fn worker_handles_full_dictation_and_offer_lifecycle_and_exits_cleanly() {
    let bin = env!("CARGO_BIN_EXE_grain-overlay");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn grain-overlay binary");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    // 1. Worker must announce Ready immediately.
    let mut line = String::new();
    reader.read_line(&mut line).expect("read Ready line");
    let ready: OverlayAction = serde_json::from_str(line.trim()).expect("parse Ready action");
    assert_eq!(ready, OverlayAction::Ready);

    let mut send = |msg: &HostMessage| {
        let json = serde_json::to_string(msg).unwrap();
        writeln!(stdin, "{json}").unwrap();
        stdin.flush().unwrap();
    };

    let placement = WindowPlacement {
        physical: true,
        x: 100,
        y: 100,
        width: 266,
        height: 50,
        dpi_scale: 1.0,
        text_scale: 1.0,
    };

    // 2. Configure + Compact dictation + mic amplitude
    send(&HostMessage::Configure {
        edge: OverlayEdge::Bottom,
        hide_compact_close: false,
        agent_notch_autohide: false,
        strings: OverlayStrings::default(),
    });
    send(&HostMessage::Show {
        placement: Some(placement),
        state: OverlayStatePayload {
            visible: true,
            state: "recording".into(),
            ready: true,
            session_id: 1,
            app_icon_enabled: true,
            ..Default::default()
        },
    });
    send(&HostMessage::MicLevel { amplitude: 0.72 });

    // 3. Expand into live-preview streaming dictation
    send(&HostMessage::Show {
        placement: Some(WindowPlacement {
            width: 400,
            height: 120,
            ..placement
        }),
        state: OverlayStatePayload {
            visible: true,
            state: "streaming".into(),
            ready: true,
            session_id: 2,
            app_icon_enabled: true,
            committed: "Hello world".into(),
            tentative: "testing live preview".into(),
            ..Default::default()
        },
    });

    // 4. Hide after dictation, then exercise exact host sequence for Add to Dictionary
    // (Update while hidden followed by Show with 400x176 placement) and Clipboard offer.
    send(&HostMessage::Hide);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let dict_state = OverlayStatePayload {
        visible: true,
        state: "dictionary".into(),
        dictionary: Some(DictionaryOfferPayload {
            id: 10,
            original: "Puneet".into(),
            corrected: "Punit".into(),
            remaining_ms: Some(10_000),
        }),
        ..Default::default()
    };
    send(&HostMessage::Update {
        state: dict_state.clone(),
        placement: None,
    });
    send(&HostMessage::Show {
        placement: Some(WindowPlacement {
            width: 400,
            height: 176,
            ..placement
        }),
        state: dict_state,
    });
    send(&HostMessage::Show {
        placement: Some(WindowPlacement {
            width: 400,
            height: 176,
            ..placement
        }),
        state: OverlayStatePayload {
            visible: true,
            state: "copy".into(),
            clipboard_offer: Some(ClipboardOfferPayload {
                id: 11,
                remaining_ms: 10_000,
            }),
            ..Default::default()
        },
    });

    // 5. Agent listening -> working -> speaking -> hide lifecycle
    let agent_placement = WindowPlacement {
        physical: true,
        x: 810,
        y: 0,
        width: 300,
        height: 24,
        dpi_scale: 1.0,
        text_scale: 1.0,
    };
    send(&HostMessage::AgentNotch {
        phase: grain_overlay::protocol::AgentNotchPhase::Starting,
        generation: 7,
        placement: Some(agent_placement),
    });
    send(&HostMessage::AgentNotch {
        phase: grain_overlay::protocol::AgentNotchPhase::Listening,
        generation: 7,
        placement: None,
    });
    send(&HostMessage::MicLevel { amplitude: 0.75 });
    send(&HostMessage::AgentNotch {
        phase: grain_overlay::protocol::AgentNotchPhase::Working,
        generation: 7,
        placement: None,
    });
    send(&HostMessage::AgentNotch {
        phase: grain_overlay::protocol::AgentNotchPhase::Speaking,
        generation: 7,
        placement: None,
    });
    send(&HostMessage::AgentNotchHide { immediate: true });

    // 6. Hide + Shutdown -> must exit cleanly with status 0.
    send(&HostMessage::Hide);
    send(&HostMessage::Shutdown);
    drop(stdin);

    let status = child.wait().expect("wait for grain-overlay exit");
    assert!(status.success(), "grain-overlay exited with {status}");
}
