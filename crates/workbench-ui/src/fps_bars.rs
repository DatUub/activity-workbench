// SPDX-License-Identifier: GPL-3.0-or-later
//! Native iced visual FPS bars, 2-pass progress bar, and build comparison logic.
use super::*;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Border, Color, Element, Length};
use std::collections::BTreeMap;
use workbench_core::flight::FlightResult;

/// Console filter pills at the top of the Results FPS comparison card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ResultsConsoleFilter {
    #[default]
    All,
    SeriesS,
    SeriesX,
}

/// Latest complete measurement per `(build, console)` for the comparison bar chart.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BuildComparisonRow {
    pub build: String,
    pub console: String,
    pub avg_fps: f64,
    pub low_1pct_fps: Option<f64>,
    pub p50_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub frames: u64,
    pub two_pass: bool,
}

pub(super) fn fps_color(fps: f64, accent: Color) -> Color {
    if fps >= 60.0 {
        appearance::SUCCESS
    } else if fps >= 30.0 {
        accent
    } else if fps >= 20.0 {
        appearance::AMBER
    } else {
        appearance::DANGER
    }
}

/// Convert `value / max_value` into integer `(filled, empty)` portions summing to 1000.
pub(super) fn bar_fill_portions(value: f64, max_value: f64) -> (u16, u16) {
    if !value.is_finite() || !max_value.is_finite() || max_value <= 0.0 || value <= 0.0 {
        return (0, 1000);
    }
    let frac = (value / max_value).clamp(0.0, 1.0);
    let filled = (frac * 1000.0).round() as u16;
    let filled = filled.min(1000);
    (filled, 1000 - filled)
}

fn bar_track<'a>(filled: u16, empty: u16, height: f32, fill_color: Color) -> Element<'a, Message> {
    let mut inner = row![].height(Length::Fixed(height)).width(Length::Fill);
    if filled > 0 {
        inner = inner.push(
            container(space().width(Length::Fill).height(Length::Fixed(height)))
                .width(Length::FillPortion(filled))
                .height(Length::Fixed(height))
                .style(move |_| container::Style {
                    background: Some(fill_color.into()),
                    border: Border::default().rounded(height / 2.0),
                    ..Default::default()
                }),
        );
    }
    if empty > 0 {
        inner = inner.push(
            space()
                .width(Length::FillPortion(empty))
                .height(Length::Fixed(height)),
        );
    }
    container(inner)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .style(move |_| container::Style {
            background: Some(appearance::RAISED.into()),
            border: Border::default().rounded(height / 2.0),
            ..Default::default()
        })
        .into()
}

pub(super) fn pill_badge<'a>(label: String, color: Color) -> Element<'a, Message> {
    container(text(label).size(11).color(color))
        .padding([2, 7])
        .style(move |_| container::Style {
            background: Some(color.scale_alpha(0.14).into()),
            border: Border::default().rounded(10).width(1).color(color.scale_alpha(0.35)),
            ..Default::default()
        })
        .into()
}

/// Compact horizontal FPS bar with label, optional badge, value, and metric detail.
pub(super) fn fps_bar_row<'a>(
    label: String,
    badge_text: Option<(String, Color)>,
    fps: f64,
    scale_max: f64,
    detail: String,
    accent: Color,
) -> Element<'a, Message> {
    let color = fps_color(fps, accent);
    let safe_max = scale_max.max(60.0);
    let (filled, empty) = bar_fill_portions(fps, safe_max);
    let mut header = row![text(label).size(13).color(appearance::TEXT)]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    if let Some((b_text, b_color)) = badge_text {
        header = header.push(pill_badge(b_text, b_color));
    }
    header = header
        .push(space().width(Length::Fill))
        .push(text(format!("{fps:.1} FPS")).size(13).color(color));
    if !detail.is_empty() {
        header = header.push(text(detail).size(11).color(appearance::MUTED));
    }
    column![header, bar_track(filled, empty, 10.0, color)]
        .spacing(3)
        .width(Length::Fill)
        .into()
}

/// Visual 2-pass progress bar with percentage and concise subtitle.
pub(super) fn progress_bar<'a>(
    fraction: f32,
    title: String,
    subtitle: String,
    accent: Color,
) -> Element<'a, Message> {
    let clamped = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (filled, empty) = bar_fill_portions(clamped as f64, 1.0);
    let pct = (clamped * 100.0).round() as u32;
    let header = row![
        text(title).size(13).color(appearance::TEXT),
        space().width(Length::Fill),
        text(format!("{pct}%")).size(13).color(accent),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let mut body = column![header, bar_track(filled, empty, 12.0, accent)]
        .spacing(4)
        .width(Length::Fill);
    if !subtitle.trim().is_empty() {
        body = body.push(text(subtitle).size(12).color(appearance::MUTED));
    }
    body.into()
}

/// Deduplicate `history` to the latest complete flight per `(build, console)`,
/// apply the selected console filter, and sort fastest-first.
pub(super) fn build_comparison_rows(
    history: &[FlightResult],
    filter: ResultsConsoleFilter,
) -> Vec<BuildComparisonRow> {
    // Assume `history` is newest-first; keep the first complete entry seen per key.
    let mut seen: BTreeMap<(String, String), BuildComparisonRow> = BTreeMap::new();
    for r in history {
        if !r.complete() {
            continue;
        }
        let console = r.console.trim().to_ascii_uppercase();
        let keep = match filter {
            ResultsConsoleFilter::All => true,
            ResultsConsoleFilter::SeriesS => console == "S",
            ResultsConsoleFilter::SeriesX => console == "X",
        };
        if !keep {
            continue;
        }
        let Some(avg_fps) = r.avg_fps() else {
            continue;
        };
        let key = (r.build.trim().to_ascii_lowercase(), console.clone());
        seen.entry(key).or_insert_with(|| {
            let frames_summary = r.envelope.frames_summary.as_ref();
            BuildComparisonRow {
                build: r.build.clone(),
                console,
                avg_fps,
                low_1pct_fps: r.low_1pct_fps(),
                p50_ms: r
                    .envelope
                    .passes
                    .iter()
                    .filter_map(|p| p.p50_ms)
                    .reduce(f64::max)
                    .or_else(|| frames_summary.map(|f| f.mean_ms)),
                p99_ms: frames_summary.map(|f| f.p99_ms),
                frames: frames_summary.map(|f| f.count).unwrap_or(0),
                two_pass: r.warmup.is_some(),
            }
        });
    }
    let mut rows: Vec<BuildComparisonRow> = seen.into_values().collect();
    rows.sort_by(|a, b| {
        b.avg_fps
            .total_cmp(&a.avg_fps)
            .then_with(|| a.build.cmp(&b.build))
            .then_with(|| a.console.cmp(&b.console))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::flight::WarmupSummary;

    #[test]
    fn bar_fill_portions_clamps_and_handles_edges() {
        assert_eq!(bar_fill_portions(0.0, 60.0), (0, 1000));
        assert_eq!(bar_fill_portions(-10.0, 60.0), (0, 1000));
        assert_eq!(bar_fill_portions(f64::NAN, 60.0), (0, 1000));
        assert_eq!(bar_fill_portions(30.0, 0.0), (0, 1000));
        assert_eq!(bar_fill_portions(30.0, 60.0), (500, 500));
        assert_eq!(bar_fill_portions(90.0, 60.0), (1000, 0));
    }

    fn synthetic_flight(build: &str, console: &str, mean_ms: f64, two_pass: bool) -> FlightResult {
        let env: workbench_core::flight::FlightResult = serde_json::from_value(serde_json::json!({
            "dir": "flights/x",
            "console": console,
            "build": build,
            "envelope": {
                "engine": "virage",
                "source": "virage-v0.7.3-dxgi",
                "virage_version": "0.7.3",
                "track_sha256": "2bac4a4037b3751c0e63d00b4e2539532c882459bea67dd40f024c6a37cb428c",
                "status": "complete",
                "ranking_eligible": false,
                "passes": (1..=6).map(|i| serde_json::json!({
                    "index": i,
                    "name": format!("zone-{i}"),
                    "status": "complete",
                    "avg_fps": 1000.0 / mean_ms
                })).collect::<Vec<_>>(),
                "frames_summary": {
                    "count": 1000,
                    "mean_ms": mean_ms,
                    "p95_ms": mean_ms + 2.0,
                    "p99_ms": mean_ms + 5.0
                }
            }
        }))
        .unwrap();
        let mut r = env;
        if two_pass {
            r.warmup = Some(WarmupSummary {
                status: "complete".into(),
                zones_completed: 6,
                avg_fps: Some(29.0),
                elapsed_secs: 180,
                skipped: false,
            });
        }
        r
    }

    #[test]
    fn build_comparison_rows_dedups_filters_and_sorts_desc() {
        let history = vec![
            synthetic_flight("vodka", "S", 25.0, true), // 40 FPS (newest)
            synthetic_flight("vodka", "S", 50.0, false), // 20 FPS (older, ignored)
            synthetic_flight("tequila", "X", 20.0, true), // 50 FPS
            synthetic_flight("larp", "S", 33.33, false), // ~30 FPS
        ];
        let all = build_comparison_rows(&history, ResultsConsoleFilter::All);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].build, "tequila");
        assert_eq!(all[1].build, "vodka");
        assert!(all[1].two_pass);
        assert_eq!(all[2].build, "larp");

        let only_s = build_comparison_rows(&history, ResultsConsoleFilter::SeriesS);
        assert_eq!(only_s.len(), 2);
        assert!(only_s.iter().all(|r| r.console == "S"));

        let only_x = build_comparison_rows(&history, ResultsConsoleFilter::SeriesX);
        assert_eq!(only_x.len(), 1);
        assert_eq!(only_x[0].build, "tequila");
    }
}
