use crate::config::{CardStyle, GridColumnsConfig};
use crate::innertube::{SubscribedChannel, VideoCard};
use crate::ui::icons::{
    icon_live_dot, icon_subscriptions, icon_volume, icon_volume_mute,
    view_avatar_image_or_badge_with_radius,
};
use crate::ui::theme::*;
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, slider, stack, text, Space};
use iced::{Alignment, Color, Element, Length};
use std::collections::HashMap;

pub const SUBSCRIPTIONS_SIDEBAR_WIDTH: f32 = 228.0;

pub struct HoverPreviewView<'a> {
    pub video_id: &'a str,
    pub frame: Option<&'a image::Handle>,
    pub muted: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub is_loading: bool,
}

fn format_preview_time(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Calculates column count and 16:9 thumbnail height matching YouTube Desktop specs
pub fn calculate_grid_layout(window_width: f32, cols_pref: GridColumnsConfig) -> (usize, f32) {
    let padding = 48.0; // 24px left + 24px right
    let col_gap = 16.0;  // --ytd-rich-grid-item-margin: 16px
    let available_width = (window_width - padding).max(280.0);

    let chunk_size: usize = match cols_pref {
        GridColumnsConfig::Cols2 => 2,
        GridColumnsConfig::Cols4 => 4,
        GridColumnsConfig::Cols5 => 5,
        GridColumnsConfig::Cols6 => 6,
        GridColumnsConfig::Auto => {
            // YouTube original desktop layout: 4 columns standard at 1080p
            if window_width < 600.0 {
                1
            } else if window_width < 960.0 {
                2
            } else if window_width < 1280.0 {
                3
            } else if window_width < 1920.0 {
                4
            } else if window_width < 2400.0 {
                5
            } else {
                6
            }
        }
    };

    let total_gaps = (chunk_size.saturating_sub(1) as f32) * col_gap;
    let card_width = (available_width - total_gaps) / (chunk_size as f32);
    // Strict 16:9 aspect ratio
    let thumb_height = ((card_width * 9.0 / 16.0).round()).clamp(100.0, 500.0);

    (chunk_size, thumb_height)
}

#[allow(clippy::too_many_arguments)]
pub fn view_video_card<'a, Message: Clone + 'static>(
    video: &'a VideoCard,
    thumb_handle: Option<&'a image::Handle>,
    blurred_thumb_handle: Option<&'a image::Handle>,
    avatar_handle: Option<&'a image::Handle>,
    blurred_avatar_handle: Option<&'a image::Handle>,
    blur_amount: f32,
    thumb_height: f32,
    card_style: CardStyle,
    hover_t: f32,
    card_tint: Option<Color>,
    hover_preview: Option<&HoverPreviewView<'a>>,
    on_open_video: impl Fn(String) -> Message + 'static,
    on_open_video_new_tab: impl Fn(String) -> Message + 'static,
    on_open_channel: impl Fn(String) -> Message + 'static,
    on_hover_enter: impl Fn(String) -> Message + 'static,
    on_hover_exit: impl Fn(String) -> Message + 'static,
    on_toggle_hover_mute: Message,
    on_hover_seek: impl Fn(f32) -> Message + Copy + 'static,
) -> Element<'a, Message> {
    let vid_id = video.video_id.clone();
    let chan_id = video.channel_id.clone();
    let blur = blur_amount.clamp(0.0, 1.0);
    let text_alpha = (1.0 - blur * 0.62).clamp(0.25, 1.0);
    let active_preview = hover_preview.filter(|hp| hp.video_id == video.video_id);

    let (thumb_radius, badge_radius, avatar_radius) = match card_style {
        CardStyle::Squircle => (12, 4, 18.0),
        CardStyle::Rectangular => (0, 0, 0.0),
    };

    // YouTube-style duration or live badge (hidden once live preview frames take over)
    let badge_element: Element<'a, Message> = if active_preview.is_some_and(|hp| hp.frame.is_some()) {
        Space::with_width(Length::Fixed(0.0)).into()
    } else if video.is_live {
        container(
            row![
                icon_live_dot(8.0),
                text("EN DIRECTO")
                    .size(11)
                    .color(iced::Color { a: text_alpha, ..iced::Color::WHITE })
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([2, 5])
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgb8(0xcc, 0x00, 0x00).into()),
            border: iced::border::rounded(badge_radius),
            text_color: Some(iced::Color::WHITE),
            ..container::Style::default()
        })
        .into()
    } else if !video.duration_str.is_empty() {
        container(
            text(&video.duration_str)
                .size(12)
                .color(iced::Color { a: text_alpha, ..iced::Color::WHITE }),
        )
        .padding([2, 4])
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgba(0.0, 0.0, 0.0, 0.8).into()),
            border: iced::border::rounded(badge_radius),
            text_color: Some(iced::Color::WHITE),
            ..container::Style::default()
        })
        .into()
    } else {
        Space::with_width(Length::Fixed(0.0)).into()
    };

    let top_controls_row: Element<'a, Message> = if let Some(hp) = active_preview {
        let mute_icon = if hp.muted {
            icon_volume_mute(15.0)
        } else {
            icon_volume(15.0)
        };
        let mute_btn = button(mute_icon)
            .padding([5, 7])
            .style(move |_t, status| {
                let alpha = match status {
                    button::Status::Hovered | button::Status::Pressed => 0.92,
                    _ => 0.78,
                };
                button::Style {
                    background: Some(Color::from_rgba(0.06, 0.06, 0.06, alpha).into()),
                    border: iced::border::rounded(14),
                    text_color: Color::WHITE,
                    ..button::Style::default()
                }
            })
            .on_press(on_toggle_hover_mute);

        row![Space::with_width(Length::Fill), mute_btn]
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    } else {
        Space::with_height(Length::Fixed(0.0)).into()
    };

    let bottom_overlay: Element<'a, Message> = if let Some(hp) = active_preview {
        if hp.frame.is_some() {
            let pos_str = format_preview_time(hp.position_secs);
            let time_label = if video.is_live {
                row![
                    icon_live_dot(7.0),
                    text("EN DIRECTO").size(11).color(Color::WHITE),
                ]
                .spacing(4)
                .align_y(Alignment::Center)
            } else if hp.duration_secs > 0.0 {
                row![text(format!("{pos_str} / {}", format_preview_time(hp.duration_secs)))
                    .size(11)
                    .color(Color::WHITE)]
            } else {
                row![text(pos_str).size(11).color(Color::WHITE)]
            };

            let mut bar_col = column![time_label].spacing(3).width(Length::Fill);
            if !video.is_live && hp.duration_secs > 0.0 {
                let frac = (hp.position_secs / hp.duration_secs).clamp(0.0, 1.0) as f32;
                bar_col = bar_col.push(
                    slider(0.0..=1.0, frac, on_hover_seek)
                        .step(0.005_f32)
                        .width(Length::Fill)
                        .height(12.0)
                        .style(youtube_seek_slider),
                );
            }

            container(bar_col)
                .width(Length::Fill)
                .padding([5, 8])
                .style(move |_t| container::Style {
                    background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.72).into()),
                    border: iced::border::rounded(thumb_radius.min(8)),
                    ..container::Style::default()
                })
                .into()
        } else if hp.is_loading {
            row![
                container(
                    text("Cargando vista previa...").size(11).color(Color::WHITE),
                )
                .padding([2, 6])
                .style(move |_t| container::Style {
                    background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.75).into()),
                    border: iced::border::rounded(badge_radius),
                    ..container::Style::default()
                }),
                Space::with_width(Length::Fill),
                badge_element,
            ]
            .align_y(Alignment::Center)
            .into()
        } else if let Some(m_badge) = video.is_members_only.then(|| {
            container(
                text("Solo para miembros")
                    .size(10)
                    .color(iced::Color { a: text_alpha, ..iced::Color::from_rgb8(0x4a, 0xde, 0x80) }),
            )
            .padding([2, 6])
            .style(move |_t| container::Style {
                background: Some(Color::from_rgba(0.05, 0.18, 0.10, 0.90).into()),
                border: iced::Border {
                    color: Color::from_rgba(0.22, 0.78, 0.42, 0.55),
                    width: 1.0,
                    radius: (badge_radius as f32).into(),
                },
                ..container::Style::default()
            })
        }) {
            row![m_badge, Space::with_width(Length::Fill), badge_element]
                .align_y(Alignment::Center)
                .into()
        } else {
            row![Space::with_width(Length::Fill), badge_element].into()
        }
    } else if video.is_members_only {
        let m_badge = container(
            text("Solo para miembros")
                .size(10)
                .color(iced::Color { a: text_alpha, ..iced::Color::from_rgb8(0x4a, 0xde, 0x80) }),
        )
        .padding([2, 6])
        .style(move |_t| container::Style {
            background: Some(Color::from_rgba(0.05, 0.18, 0.10, 0.90).into()),
            border: iced::Border {
                color: Color::from_rgba(0.22, 0.78, 0.42, 0.55),
                width: 1.0,
                radius: (badge_radius as f32).into(),
            },
            ..container::Style::default()
        });
        row![m_badge, Space::with_width(Length::Fill), badge_element]
            .align_y(Alignment::Center)
            .into()
    } else {
        row![Space::with_width(Length::Fill), badge_element].into()
    };

    let badge_overlay = container(
        column![
            top_controls_row,
            Space::with_height(Length::Fill),
            bottom_overlay,
        ],
    )
    .width(Length::Fill)
    .height(Length::Fixed(thumb_height))
    .padding(6);

    let active_thumb = if blur > 0.20 {
        blurred_thumb_handle.or(thumb_handle)
    } else {
        thumb_handle
    };

    let base_thumb: Element<'a, Message> = if let Some(hp) = active_preview.filter(|p| p.frame.is_some()) {
        image(hp.frame.unwrap().clone())
            .width(Length::Fill)
            .height(Length::Fixed(thumb_height))
            .content_fit(iced::ContentFit::Cover)
            .into()
    } else if let Some(h) = active_thumb {
        image(h.clone())
            .width(Length::Fill)
            .height(Length::Fixed(thumb_height))
            .content_fit(iced::ContentFit::Cover)
            .into()
    } else {
        container(Space::with_width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(thumb_height))
            .style(move |_theme| container::Style {
                background: Some(iced::Color::from_rgb8(0x18, 0x18, 0x18).into()),
                border: iced::border::rounded(thumb_radius),
                ..container::Style::default()
            })
            .into()
    };

    let thumb_element: Element<'a, Message> = if blur > 0.02 {
        let frost_alpha = (blur * 0.42).clamp(0.0, 0.55);
        let frost_layer = container(Space::with_width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(thumb_height))
            .style(move |_t| container::Style {
                background: Some(iced::Color::from_rgba(0.07, 0.07, 0.09, frost_alpha).into()),
                border: iced::border::rounded(thumb_radius),
                ..container::Style::default()
            });
        container(stack![base_thumb, frost_layer, badge_overlay])
            .width(Length::Fill)
            .height(Length::Fixed(thumb_height))
            .style(move |_t| container::Style {
                border: iced::border::rounded(thumb_radius),
                ..container::Style::default()
            })
            .into()
    } else {
        container(stack![base_thumb, badge_overlay])
            .width(Length::Fill)
            .height(Length::Fixed(thumb_height))
            .style(move |_t| container::Style {
                border: iced::border::rounded(thumb_radius),
                ..container::Style::default()
            })
            .into()
    };

    let active_avatar = if blur > 0.20 {
        blurred_avatar_handle.or(avatar_handle)
    } else {
        avatar_handle
    };

    // YouTube Desktop avatar: 36x36 (circular or rectangular based on setting)
    let avatar = view_avatar_image_or_badge_with_radius(&video.channel_name, active_avatar, 36.0, 14.0, avatar_radius);

    let channel_avatar_btn = button(avatar)
        .style(ghost_button)
        .padding(0)
        .on_press(on_open_channel(chan_id.clone()));

    // YouTube displays titles up to 2 full lines (around 85 chars)
    let title_cow: std::borrow::Cow<'a, str> = if video.title.chars().count() > 88 {
        let mut t: String = video.title.chars().take(85).collect();
        t.push_str("...");
        std::borrow::Cow::Owned(t)
    } else {
        std::borrow::Cow::Borrowed(&video.title)
    };

    let title_color = iced::Color {
        a: text_alpha,
        ..COLOR_TEXT_PRIMARY
    };
    let secondary_color = iced::Color {
        a: text_alpha,
        ..COLOR_TEXT_SECONDARY
    };

    let title_elem = text(title_cow)
        .size(14)
        .line_height(iced::widget::text::LineHeight::Relative(1.25))
        .color(title_color);

    let chan_cow: std::borrow::Cow<'a, str> = if video.channel_name.chars().count() > 30 {
        let mut s: String = video.channel_name.chars().take(28).collect();
        s.push_str("...");
        std::borrow::Cow::Owned(s)
    } else {
        std::borrow::Cow::Borrowed(&video.channel_name)
    };

    let channel_btn = button(
        text(chan_cow)
            .size(12)
            .color(secondary_color),
    )
    .style(ghost_button)
    .padding(0)
    .on_press(on_open_channel(chan_id));

    // Formatear línea 3: Canal • views • hora
    let suffix_trimmed = video.meta_suffix.trim();
    let meta_suffix_text = if suffix_trimmed.is_empty() {
        String::new()
    } else if suffix_trimmed.starts_with('•') {
        format!(" {}", suffix_trimmed)
    } else {
        format!(" • {}", suffix_trimmed)
    };

    let meta_line = row![
        channel_btn,
        text(meta_suffix_text)
            .size(12)
            .color(secondary_color),
    ]
    .spacing(0)
    .align_y(Alignment::Center);

    let members_meta_badge: Option<Element<'a, Message>> = if video.is_members_only {
        Some(
            container(
                text("Miembros")
                    .size(10)
                    .color(iced::Color { a: text_alpha, ..iced::Color::from_rgb8(0x4a, 0xde, 0x80) }),
            )
            .padding([1, 6])
            .style(move |_t| container::Style {
                background: Some(Color::from_rgba(0.05, 0.18, 0.10, 0.75).into()),
                border: iced::Border {
                    color: Color::from_rgba(0.22, 0.78, 0.42, 0.45),
                    width: 1.0,
                    radius: (badge_radius as f32).into(),
                },
                ..container::Style::default()
            })
            .into(),
        )
    } else {
        None
    };

    // Contenido a la derecha del avatar:
    // Línea 1 y 2: Título completo (2 líneas)
    // Línea 3: Canal views y hora
    let info_col: Element<'a, Message> = if blur > 0.08 {
        let pill_alpha = (blur * 0.36).clamp(0.0, 0.45);
        let mut text_col = column![
            title_elem,
            meta_line,
        ]
        .spacing(4)
        .width(Length::Fill);
        if let Some(mb) = members_meta_badge {
            text_col = text_col.push(mb);
        }

        let blur_bars = column![
            container(Space::with_width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fixed(14.0))
                .style(move |_t| container::Style {
                    background: Some(iced::Color::from_rgba(0.22, 0.22, 0.26, pill_alpha).into()),
                    border: iced::border::rounded(thumb_radius.min(4)),
                    ..container::Style::default()
                }),
            container(Space::with_width(Length::Fixed(140.0)))
                .width(Length::Fixed(140.0))
                .height(Length::Fixed(12.0))
                .style(move |_t| container::Style {
                    background: Some(iced::Color::from_rgba(0.18, 0.18, 0.22, pill_alpha).into()),
                    border: iced::border::rounded(thumb_radius.min(4)),
                    ..container::Style::default()
                }),
        ]
        .spacing(4)
        .padding([2, 0]);

        stack![text_col, blur_bars].into()
    } else {
        let mut col = column![
            title_elem,
            meta_line,
        ]
        .spacing(4);
        if let Some(mb) = members_meta_badge {
            col = col.push(mb);
        }
        col.into()
    };

    let details_row = row![channel_avatar_btn, info_col]
        .spacing(12)
        .align_y(Alignment::Start);

    let card_content = column![thumb_element, details_row]
        .spacing(10);

    let card_btn = button(card_content)
        .style(home_card_tinted_button(card_style, hover_t, card_tint))
        .padding(6)
        .width(Length::FillPortion(1))
        .on_press(on_open_video(vid_id.clone()));

    mouse_area(card_btn)
        .on_enter(on_hover_enter(vid_id.clone()))
        .on_exit(on_hover_exit(vid_id.clone()))
        .on_middle_press(on_open_video_new_tab(vid_id))
        .into()
}

pub fn view_skeleton_card<'a, Message: 'static>(thumb_height: f32, card_style: CardStyle) -> Element<'a, Message> {
    let (thumb_radius, _badge_radius, avatar_radius) = match card_style {
        CardStyle::Squircle => (12, 4, 18.0),
        CardStyle::Rectangular => (0, 0, 0.0),
    };

    let thumb_box = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(thumb_height))
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgb8(0x1a, 0x1a, 0x1a).into()),
            border: iced::border::rounded(thumb_radius),
            ..container::Style::default()
        });

    let avatar_box = container(Space::with_width(Length::Fixed(36.0)))
        .width(Length::Fixed(36.0))
        .height(Length::Fixed(36.0))
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgb8(0x22, 0x22, 0x22).into()),
            border: iced::border::rounded(avatar_radius),
            ..container::Style::default()
        });

    let line_1 = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(14.0))
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgb8(0x24, 0x24, 0x24).into()),
            border: iced::border::rounded(thumb_radius.min(4)),
            ..container::Style::default()
        });

    let line_2 = container(Space::with_width(Length::FillPortion(2)))
        .width(Length::FillPortion(2))
        .height(Length::Fixed(14.0))
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgb8(0x24, 0x24, 0x24).into()),
            border: iced::border::rounded(thumb_radius.min(4)),
            ..container::Style::default()
        });

    let line_meta = container(Space::with_width(Length::Fixed(200.0)))
        .width(Length::Fixed(200.0))
        .height(Length::Fixed(12.0))
        .style(move |_t| container::Style {
            background: Some(iced::Color::from_rgb8(0x1e, 0x1e, 0x1e).into()),
            border: iced::border::rounded(thumb_radius.min(4)),
            ..container::Style::default()
        });

    let details_row = row![
        avatar_box,
        column![line_1, line_2, line_meta].spacing(5).width(Length::Fill),
    ]
    .spacing(12)
    .align_y(Alignment::Start);

    container(column![thumb_box, details_row].spacing(10))
        .padding(6)
        .width(Length::FillPortion(1))
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_home_grid<'a, Message: Clone + 'static>(
    videos: &'a [VideoCard],
    thumbnail_cache: &'a HashMap<String, image::Handle>,
    blurred_cache: &'a HashMap<String, image::Handle>,
    blur_amount: f32,
    window_width: f32,
    card_style: CardStyle,
    home_columns: GridColumnsConfig,
    is_loading_more: bool,
    hovered_card: Option<(&'a str, f32)>,
    card_tints: &'a HashMap<String, Color>,
    hover_preview: Option<HoverPreviewView<'a>>,
    on_open_video: impl Fn(String) -> Message + Copy + 'static,
    on_open_video_new_tab: impl Fn(String) -> Message + Copy + 'static,
    on_open_channel: impl Fn(String) -> Message + Copy + 'static,
    on_hover_enter: impl Fn(String) -> Message + Copy + 'static,
    on_hover_exit: impl Fn(String) -> Message + Copy + 'static,
    on_toggle_hover_mute: Message,
    on_hover_seek: impl Fn(f32) -> Message + Copy + 'static,
    on_scroll: impl Fn(iced::widget::scrollable::Viewport) -> Message + 'static,
) -> Element<'a, Message> {
    let (chunk_size, thumb_height) = calculate_grid_layout(window_width, home_columns);

    // Spacing between rows: 40px (--ytd-rich-grid-row-margin: 40px)
    let mut grid = column![].spacing(40).width(Length::Fill);

    if videos.is_empty() {
        // Immediate skeleton grid matching YouTube layout
        for _row_idx in 0..3 {
            let mut row_cards = row![].spacing(16).width(Length::Fill);
            for _col_idx in 0..chunk_size {
                row_cards = row_cards.push(view_skeleton_card(thumb_height, card_style));
            }
            grid = grid.push(row_cards);
        }
    } else {
        for chunk in videos.chunks(chunk_size) {
            let mut row_cards = row![].spacing(16).width(Length::Fill);
            let chunk_len = chunk.len();
            for video in chunk {
                let thumb = thumbnail_cache.get(&video.thumbnail_url);
                let blurred_thumb = blurred_cache.get(&video.thumbnail_url);
                let avatar = thumbnail_cache.get(&video.channel_avatar);
                let blurred_avatar = blurred_cache.get(&video.channel_avatar);
                let hover_t = hovered_card
                    .filter(|(id, _)| *id == video.video_id)
                    .map(|(_, t)| t)
                    .unwrap_or(0.0);
                let card_tint = card_tints.get(&video.thumbnail_url).copied();
                row_cards = row_cards.push(view_video_card(
                    video,
                    thumb,
                    blurred_thumb,
                    avatar,
                    blurred_avatar,
                    blur_amount,
                    thumb_height,
                    card_style,
                    hover_t,
                    card_tint,
                    hover_preview.as_ref(),
                    on_open_video,
                    on_open_video_new_tab,
                    on_open_channel,
                    on_hover_enter,
                    on_hover_exit,
                    on_toggle_hover_mute.clone(),
                    on_hover_seek,
                ));
            }
            for _ in chunk_len..chunk_size {
                row_cards = row_cards.push(Space::with_width(Length::FillPortion(1)));
            }
            grid = grid.push(row_cards);
        }
        if is_loading_more {
            let mut skeleton_row = row![].spacing(16).width(Length::Fill);
            for _ in 0..chunk_size {
                skeleton_row = skeleton_row.push(view_skeleton_card(thumb_height, card_style));
            }
            grid = grid.push(skeleton_row);
        }
    }

    container(
        scrollable(
            container(grid)
                .padding(iced::Padding {
                    top: 24.0,
                    right: 24.0,
                    bottom: 40.0,
                    left: 24.0,
                })
                .width(Length::Fill),
        )
        .id(iced::widget::scrollable::Id::new("home_scrollable"))
        .on_scroll(on_scroll)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .clip(true)
    .style(main_container)
    .into()
}

pub fn view_subscriptions_sidebar<'a, Message: Clone + 'static>(
    channels: &'a [SubscribedChannel],
    thumbnail_cache: &'a HashMap<String, image::Handle>,
    on_open_channel: impl Fn(String) -> Message + Copy + 'static,
    on_open_all_subscriptions: Message,
) -> Element<'a, Message> {
    let header_btn = button(
        row![
            icon_subscriptions(16.0),
            text("Suscripciones").size(14).color(COLOR_TEXT_PRIMARY),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .style(ghost_button)
    .padding([8, 12])
    .width(Length::Fill)
    .on_press(on_open_all_subscriptions);

    let mut list_col = column![header_btn].spacing(2).width(Length::Fill);

    if channels.is_empty() {
        list_col = list_col.push(
            container(
                text("Iniciá sesión para ver tus suscripciones.")
                    .size(12)
                    .color(COLOR_TEXT_SECONDARY),
            )
            .padding([8, 12]),
        );
    } else {
        for ch in channels {
            let avatar_handle = thumbnail_cache.get(&ch.avatar_url);
            let avatar = view_avatar_image_or_badge_with_radius(&ch.title, avatar_handle, 24.0, 11.0, 12.0);
            let title_str: std::borrow::Cow<'a, str> = if ch.title.chars().count() > 20 {
                let mut s: String = ch.title.chars().take(18).collect();
                s.push_str("...");
                std::borrow::Cow::Owned(s)
            } else {
                std::borrow::Cow::Borrowed(&ch.title)
            };

            let status_badge: Element<'a, Message> = if ch.is_live {
                icon_live_dot(8.0)
            } else if ch.has_new_content {
                container(Space::with_width(Length::Fixed(5.0)).height(Length::Fixed(5.0)))
                    .width(Length::Fixed(5.0))
                    .height(Length::Fixed(5.0))
                    .style(|_t| container::Style {
                        background: Some(Color::from_rgb8(0x3e, 0xa6, 0xff).into()),
                        border: iced::border::rounded(2.5),
                        ..container::Style::default()
                    })
                    .into()
            } else {
                Space::with_width(Length::Fixed(0.0)).into()
            };

            let row_btn = button(
                row![
                    avatar,
                    text(title_str).size(13).color(COLOR_TEXT_PRIMARY).width(Length::Fill),
                    status_badge,
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .style(ghost_button)
            .padding([7, 12])
            .width(Length::Fill)
            .on_press(on_open_channel(ch.channel_id.clone()));

            list_col = list_col.push(row_btn);
        }
    }

    container(
        scrollable(
            container(list_col)
                .padding(iced::Padding {
                    top: 12.0,
                    right: 6.0,
                    bottom: 24.0,
                    left: 8.0,
                })
                .width(Length::Fill),
        )
        .height(Length::Fill),
    )
    .width(Length::Fixed(SUBSCRIPTIONS_SIDEBAR_WIDTH))
    .height(Length::Fill)
    .style(|_t| container::Style {
        background: Some(color_bg().into()),
        border: iced::Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}
