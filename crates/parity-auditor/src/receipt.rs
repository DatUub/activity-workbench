// SPDX-License-Identifier: GPL-3.0-or-later
//! Artifact-absence classification and human-readable receipt formatting.

use activity_core::telemetry::ParityReceipt;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAbsenceCause {
    MenuStall,
    PresentWedge,
    Rdna4DeviceRemoved,
    VendorPackaging,
    Timeout,
    Unknown,
}

impl ArtifactAbsenceCause {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::MenuStall => "menu_stall",
            Self::PresentWedge => "present_wedge",
            Self::Rdna4DeviceRemoved => "rdna4_device_removed",
            Self::VendorPackaging => "vendor_packaging",
            Self::Timeout => "timeout",
            Self::Unknown => "unknown",
        }
    }
}

/// Triangulate why `run_01.json` / `run_01.csv` were not emitted.
pub fn classify_missing_artifacts(
    port_log: &str,
    slice_text: &str,
    truekeys_log_tail: Option<&str>,
    present_stall_detected: bool,
    exit_code: Option<i32>,
    timed_out: bool,
) -> ArtifactAbsenceCause {
    let port_low = port_log.to_ascii_lowercase();
    let slice_low = slice_text.to_ascii_lowercase();
    let tk_low = truekeys_log_tail.unwrap_or("").to_ascii_lowercase();

    if port_low.contains("0x887a0005")
        || port_low.contains("0x887a0006")
        || port_low.contains("device removed")
        || exit_code == Some(-2005270523) // 0x887A0005 signed i32
    {
        return ArtifactAbsenceCause::Rdna4DeviceRemoved;
    }
    if present_stall_detected {
        return ArtifactAbsenceCause::PresentWedge;
    }
    if !timed_out
        && (port_low.contains("larp_shader_replace")
            || port_low.contains("shader-replace")
            || port_low.contains("get-runtimes.ps1")
            || port_low.contains("missing d3d12"))
    {
        return ArtifactAbsenceCause::VendorPackaging;
    }
    let harness_waiting = slice_low.contains("waiting for a live world")
        || slice_low.contains("harness: waiting");
    let truekeys_menu = tk_low.contains("state menu");
    let session_not_in_world = port_low.contains("out of world")
        || port_low.contains("not in world")
        || port_low.contains("being made");
    if harness_waiting && (truekeys_menu || session_not_in_world) {
        return ArtifactAbsenceCause::MenuStall;
    }
    if timed_out {
        return ArtifactAbsenceCause::Timeout;
    }
    ArtifactAbsenceCause::Unknown
}

/// Format a concise Markdown summary for Discord build tickets and `#staff-audit`.
pub fn format_receipt_markdown(
    receipt: &ParityReceipt,
    absence_cause: Option<ArtifactAbsenceCause>,
) -> String {
    let mut lines = Vec::new();
    let status = if receipt.parity_ok { "PASS" } else { "DIRTY / MISMATCH" };
    lines.push(format!(
        "**Parity Receipt (`{}`)** — **{}** · parser `{}` · G2 `{}`",
        receipt.profile,
        status,
        receipt.gate_evidence.parser_id,
        receipt.gate_evidence.g2_display_status.to_ascii_uppercase()
    ));
    if let Some(cause) = absence_cause {
        lines.push(format!("- Missing flight artifact cause: `{}`", cause.as_str()));
    }
    if let Some(ref fp) = receipt.gate_evidence.port_cfg_fingerprint {
        lines.push(format!("- Port fingerprint: `{fp}`"));
    }
    if !receipt.mismatches.is_empty() {
        lines.push("- **Mismatches:**".to_string());
        for m in &receipt.mismatches {
            let tag = if m.configurable { "configurable" } else { "unconfigurable" };
            lines.push(format!(
                "  - `{}`: expected `{}` vs actual `{}` ({tag}: {})",
                m.setting_key, m.expected, m.actual, m.reason
            ));
        }
    }
    if !receipt.lossy_shortcuts.is_empty() {
        lines.push("- **Lossy shortcuts (Lead review — no auto-deduction):**".to_string());
        for s in &receipt.lossy_shortcuts {
            lines.push(format!("  - `{}`: {} ({})", s.code, s.evidence_line, s.suggested_note));
        }
    }
    lines.join("\n")
}
