// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline desktop equivalents of activity.wtf's dark F5 theme and --site-swatch-*.
//! The accent in settings uses the same lower-case key as activity:accent.
use super::*;
use iced::theme::palette::{Extended, Pair};
use iced::widget::{button as btn, canvas};
use iced::{Alignment, Border, Point};

pub const SURFACE: Color = iced::color!(0x1a1a1d);
pub const INSET: Color = iced::color!(0x121214);
pub const RAISED: Color = iced::color!(0x26262a);
pub const EDGE: Color = iced::color!(0x333338);
pub const TEXT: Color = iced::color!(0xf4f4f5);
pub const MUTED: Color = iced::color!(0xa3a3ab);
pub const SUCCESS: Color = iced::color!(0x4cc38a);
pub const AMBER: Color = iced::color!(0xe8b04a);
pub const DANGER: Color = iced::color!(0xff6369);
const INK: Color = iced::color!(0x111113);
pub const DISPLAY: Font = Font::with_name("Urbanist");
pub const UI: Font = Font::with_name("Questrial");
pub const LABEL: Font = Font::with_name("Numans");
pub const FONTS: [&[u8]; 3] = [
    include_bytes!("../../../assets/fonts/urbanist/urbanist.ttf"),
    include_bytes!("../../../assets/fonts/questrial/questrial.ttf"),
    include_bytes!("../../../assets/fonts/numans/numans.ttf"),
];

#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct Accent(pub &'static str, pub Color);
pub(super) const ACCENTS: [Accent; 12] = [
    Accent("pink", iced::color!(0xff4fa3)),
    Accent("red", iced::color!(0xff3d4a)),
    Accent("purple", iced::color!(0xc46bff)),
    Accent("violet", iced::color!(0x8f7bff)),
    Accent("blue", iced::color!(0x4d9fff)),
    Accent("cyan", iced::color!(0x2fd5e8)),
    Accent("teal", iced::color!(0x12a594)),
    Accent("green", iced::color!(0x3ddc84)),
    Accent("lime", iced::color!(0x9dff3a)),
    Accent("yellow", iced::color!(0xffd60a)),
    Accent("orange", iced::color!(0xff6b1a)),
    Accent("white", iced::color!(0xececf0)),
];
impl Accent {
    pub fn for_settings(settings: &Settings) -> Self {
        ACCENTS
            .iter()
            .copied()
            .find(|a| a.0 == settings.accent)
            .unwrap_or(ACCENTS[0])
    }
}
pub fn theme(app: &AppState) -> Theme {
    let Accent(name, color) = Accent::for_settings(&app.settings);
    Theme::custom_with_fn(
        name,
        iced::theme::Palette {
            background: iced::color!(0x0f0f11),
            text: TEXT,
            primary: color,
            success: SUCCESS,
            warning: AMBER,
            danger: DANGER,
        },
        |p| {
            let mut ext = Extended::generate(p);
            ext.primary.base = Pair {
                color: p.primary,
                text: INK,
            };
            ext.secondary.base = Pair {
                color: RAISED,
                text: TEXT,
            };
            ext.secondary.strong = Pair {
                color: EDGE,
                text: TEXT,
            };
            ext.background.weakest = Pair {
                color: INSET,
                text: TEXT,
            };
            ext.background.weaker = Pair {
                color: SURFACE,
                text: TEXT,
            };
            ext.background.weak = Pair {
                color: RAISED,
                text: TEXT,
            };
            ext.background.strong = Pair {
                color: EDGE,
                text: TEXT,
            };
            ext.background.strongest = Pair {
                color: MUTED,
                text: INK,
            };
            ext
        },
    )
}

pub fn primary(theme: &Theme, status: btn::Status) -> btn::Style {
    let mut style = btn::primary(theme, status);
    if status == btn::Status::Disabled {
        style.background = Some(RAISED.into());
        style.text_color = MUTED;
    }
    style.border = Border::default().rounded(24);
    style
}

pub fn secondary(theme: &Theme, status: btn::Status) -> btn::Style {
    let (bg, fg, line) = match status {
        btn::Status::Disabled => (SURFACE, iced::color!(0x76767f), RAISED),
        btn::Status::Hovered => (EDGE, TEXT, theme.palette().primary.scale_alpha(0.7)),
        btn::Status::Pressed => (INSET, theme.palette().primary, EDGE),
        _ => (RAISED, TEXT, iced::color!(0x404046)),
    };
    btn::Style {
        background: Some(bg.into()),
        text_color: fg,
        border: Border::default().rounded(18).width(1).color(line),
        ..Default::default()
    }
}

pub fn picker(selected: Accent) -> Element<'static, Message> {
    let mut choices = row![].spacing(7).align_y(Alignment::Center);
    for swatch in ACCENTS {
        let active = swatch == selected;
        let dot = container(space().width(20).height(20)).style(move |_| container::Style {
            background: Some(swatch.1.into()),
            border: Border::default().rounded(20),
            ..Default::default()
        });
        let item = button(dot)
            .padding(4)
            .on_press(Message::SelectAccent(swatch))
            .style(move |_, s| {
                let edge = if active {
                    swatch.1
                } else if s == btn::Status::Hovered {
                    TEXT
                } else {
                    Color::TRANSPARENT
                };
                btn::Style {
                    border: Border::default().width(1.5).rounded(18).color(edge),
                    ..Default::default()
                }
            });
        choices = choices.push(
            iced::widget::tooltip(
                item,
                text(swatch.0).size(14),
                iced::widget::tooltip::Position::Bottom,
            )
            .padding(6),
        );
    }
    choices
        .push(
            text(selected.0.to_ascii_uppercase())
                .size(11)
                .font(LABEL)
                .color(selected.1),
        )
        .into()
}

// Draw a subtle, static set of flowing lines, scaled to the desktop viewport.
// Geometry is retained while the window size and accent stay the same.
#[derive(Default)]
pub struct Waves(pub canvas::Cache);
impl canvas::Program<Message> for Waves {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        vec![self.0.draw(renderer, bounds.size(), |frame| {
            let (w, h) = (bounds.width, bounds.height);
            for i in 0..30 {
                let t = i as f32 / 29.;
                let path = canvas::Path::new(|p| {
                    for j in 0..=125 {
                        let x = j as f32 / 125.;
                        let y = 0.37
                            + 0.34 * t
                            + 0.093 * (x * 6.9 + 1.7 * t).sin()
                            + 0.054 * (x * 15. - t * 3.1).sin();
                        let pt = Point::new(w * x, h * y);
                        if j == 0 {
                            p.move_to(pt)
                        } else {
                            p.line_to(pt)
                        }
                    }
                });
                frame.stroke(
                    &path,
                    canvas::Stroke::default().with_width(1.2).with_color(
                        theme
                            .palette()
                            .primary
                            .scale_alpha(0.105 + 0.09 * (t * std::f32::consts::PI).sin()),
                    ),
                );
            }
        })]
    }
}
