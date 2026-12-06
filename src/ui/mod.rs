pub mod channel_view;
pub mod home_view;
pub mod icons;
pub mod osd_controls;
pub mod theme;
pub mod video_widget;
pub mod watch_view;

use crate::cache_manager::{format_size, limit_to_index, CACHE_LIMIT_LABELS};
use crate::config::AutoDeletePeriod;
use crate::config::{PreferredAudioLanguage, PreferredCodec, PreferredResolution};
use crate::power_manager::PowerProfile;
use crate::ui::icons::*;
use crate::ui::theme::*;
use iced::widget::{button, canvas, column, container, image, mouse_area, row, scrollable, slider, stack, text, text_input, Column, Space};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

pub use crate::config::VideoTab;

/// Renders a smooth travelling perimeter glow around the tab that is currently playing a video.
#[derive(Debug, Clone, Copy)]
struct PlayingTabGlowBorder {
    phase: f32,
    is_active_tab: bool,
}

impl<Message> canvas::Program<Message> for PlayingTabGlowBorder {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;
        if w < 4.0 || h < 4.0 {
            return vec![];
        }

        let center = Point::new(w * 0.5, h * 0.5);
        let angle = self.phase * std::f32::consts::TAU;
        let radius = (w.hypot(h)) * 0.55;
        let start = Point::new(center.x - angle.cos() * radius, center.y - angle.sin() * radius);
        let end = Point::new(center.x + angle.cos() * radius, center.y + angle.sin() * radius);

        let base_alpha = if self.is_active_tab { 0.45 } else { 0.25 };
        let base_color = iced::Color::from_rgba(1.0, 0.20, 0.20, base_alpha);
        let mid_glow = iced::Color::from_rgba(1.0, 0.28, 0.28, 0.92);
        let peak_glow = iced::Color::from_rgba(1.0, 0.78, 0.78, 1.0);

        let grad = canvas::gradient::Linear::new(start, end)
            .add_stop(0.0, base_color)
            .add_stop(0.32, base_color)
            .add_stop(0.46, mid_glow)
            .add_stop(0.50, peak_glow)
            .add_stop(0.54, mid_glow)
            .add_stop(0.68, base_color)
            .add_stop(1.0, base_color);

        // Soft outer halo stroke
        let outer_halo = canvas::gradient::Linear::new(start, end)
            .add_stop(0.0, iced::Color::TRANSPARENT)
            .add_stop(0.35, iced::Color::TRANSPARENT)
            .add_stop(0.50, iced::Color::from_rgba(1.0, 0.22, 0.22, 0.42))
            .add_stop(0.65, iced::Color::TRANSPARENT)
            .add_stop(1.0, iced::Color::TRANSPARENT);

        let halo_path = canvas::Path::rounded_rectangle(
            Point::new(0.75, 0.75),
            iced::Size::new((w - 1.5).max(1.0), (h - 1.5).max(1.0)),
            6.0.into(),
        );
        frame.stroke(
            &halo_path,
            canvas::Stroke {
                style: canvas::Style::Gradient(canvas::Gradient::Linear(outer_halo)),
                width: 3.2,
                ..canvas::Stroke::default()
            },
        );

        let border_path = canvas::Path::rounded_rectangle(
            Point::new(1.0, 1.0),
            iced::Size::new((w - 2.0).max(1.0), (h - 2.0).max(1.0)),
            6.0.into(),
        );
        frame.stroke(
            &border_path,
            canvas::Stroke {
                style: canvas::Style::Gradient(canvas::Gradient::Linear(grad)),
                width: 1.8,
                ..canvas::Stroke::default()
            },
        );

        vec![frame.into_geometry()]
    }
}

fn nav_tab_button<'a, Message: Clone + 'static>(
    icon: Element<'a, Message>,
    is_active: bool,
    on_press: Message,
) -> iced::widget::Button<'a, Message> {
    button(icon)
        .style(move |_t, status| {
            if is_active {
                button::Style {
                    background: Some(iced::Color::from_rgb8(0xcc, 0x00, 0x00).into()),
                    border: iced::border::rounded(6).color(iced::Color::from_rgb8(0xff, 0x33, 0x33)).width(1.0),
                    ..button::Style::default()
                }
            } else {
                ghost_button(_t, status)
            }
        })
        .padding([6, 8])
        .on_press(on_press)
}

/// Height of a single tab pill. It is identical in one-row and two-row mode so
/// the first row never changes size when the second row appears.
pub fn tab_pill_height(custom_titlebar: bool, is_maximized: bool) -> f32 {
    let fitts_top = custom_titlebar && is_maximized;
    if fitts_top { 44.0 } else { 38.0 }
}

/// Total height reserved for the top header, including the animated second row.
pub fn header_height(custom_titlebar: bool, is_maximized: bool, second_row_progress: f32) -> f32 {
    let progress = second_row_progress.clamp(0.0, 1.0);
    if progress <= 0.001 {
        56.0
    } else {
        let tab_h = tab_pill_height(custom_titlebar, is_maximized);
        56.0 + (tab_h + 6.0) * progress
    }
}

/// Width estimate for a tab pill based on its displayed title. Keeping this
/// in one place lets both the view and the scroll logic agree on overflow.
pub fn tab_display_title(title: &str) -> String {
    if title.chars().count() > 30 {
        let mut t: String = title.chars().take(28).collect();
        t.push_str("..");
        t
    } else if title.is_empty() {
        "Nueva pestaña".to_string()
    } else {
        title.to_string()
    }
}

pub fn estimate_tab_width(title: &str, is_playing: bool) -> f32 {
    let char_count = tab_display_title(title).chars().count() as f32;
    (char_count * 7.2 + if is_playing { 62.0 } else { 46.0 }).clamp(158.4, 248.0)
}

/// Horizontal space available to the tab strip, excluding navigation, search,
/// account and CSD window controls.
pub fn tabs_available_width(
    window_width: f32,
    search_bar_width: f32,
    is_authenticated: bool,
    user_name: Option<&str>,
    is_incognito: bool,
    custom_titlebar: bool,
) -> f32 {
    let name_width = user_name
        .map(|name| (name.chars().count() as f32 * 8.0).clamp(32.0, 200.0))
        .unwrap_or(0.0);
    let profile_reserved_width = if is_authenticated {
        28.0 + 8.0 + name_width
    } else {
        140.0
    };
    let right_account_width = profile_reserved_width
        + 8.0
        + 32.0
        + if is_incognito { 8.0 + 96.0 } else { 0.0 };
    let csd_controls_width = if custom_titlebar { 136.0 + 32.0 } else { 0.0 };
    let non_tabs_width = 240.0 + search_bar_width + right_account_width + csd_controls_width;
    (window_width - non_tabs_width).max(80.0)
}

/// Minimum width a tab can shrink to when packing the first row.
pub const MIN_TAB_WIDTH: f32 = 108.0;

/// Distributes tab indices over at most two rows using the real rendered
/// widths. Tabs are first packed at their natural width, then the row is
/// allowed to shrink its tabs down to `MIN_TAB_WIDTH` so it can hold as many
/// tabs as possible without wasting horizontal space.
pub fn split_tabs_into_rows_with_widths(
    widths: &[f32],
    available_width: f32,
) -> (Vec<usize>, Vec<usize>) {
    if widths.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let n = widths.len();
    let mut k = 0usize;
    let mut natural_sum = 0.0_f32;

    // First pass: fit at natural width.
    for (idx, width) in widths.iter().enumerate() {
        let add = *width + if k > 0 { 6.0 } else { 0.0 };
        if k == 0 || natural_sum + add <= available_width {
            natural_sum += add;
            k = idx + 1;
        } else {
            break;
        }
    }

    // Second pass: try to squeeze more tabs into the first row.
    while k < n {
        let candidate = k + 1;
        let min_total: f32 = widths[..candidate]
            .iter()
            .enumerate()
            .map(|(idx, width)| width.min(MIN_TAB_WIDTH) + if idx > 0 { 6.0 } else { 0.0 })
            .sum();
        if min_total <= available_width {
            k = candidate;
        } else {
            break;
        }
    }

    ((0..k).collect(), (k..n).collect())
}

/// Distributes the available row width among the given tabs. If the tabs fit,
/// they grow to use all the space; if they don't, they shrink towards the
/// minimum before the overflow row takes over.
pub fn distribute_row_widths(
    indices: &[usize],
    base_widths: &[f32],
    available_width: f32,
) -> Vec<f32> {
    let count = indices.len();
    if count == 0 {
        return Vec::new();
    }

    let gaps = 6.0 * (count.saturating_sub(1)) as f32;
    let target = (available_width - gaps).max(0.0);
    let bases: Vec<f32> = indices
        .iter()
        .map(|idx| base_widths.get(*idx).copied().unwrap_or(MIN_TAB_WIDTH))
        .collect();
    let mins: Vec<f32> = bases.iter().map(|w| (*w).min(MIN_TAB_WIDTH)).collect();
    let sum_base: f32 = bases.iter().sum();

    if sum_base <= target {
        // Grow proportionally so the row reaches the full available width.
        let extra = target - sum_base;
        let denom = sum_base.max(1.0);
        bases
            .iter()
            .map(|width| *width + extra * (*width / denom))
            .collect()
    } else {
        // Shrink proportionally to each tab's available headroom.
        let headroom: Vec<f32> = bases
            .iter()
            .zip(mins.iter())
            .map(|(base, min)| (*base - *min).max(0.0))
            .collect();
        let sum_headroom: f32 = headroom.iter().sum();
        let reduction = sum_base - target;

        if sum_headroom <= 0.0 || reduction >= sum_headroom {
            mins
        } else {
            let factor = reduction / sum_headroom;
            bases
                .iter()
                .zip(headroom.iter())
                .map(|(base, room)| *base - *room * factor)
                .collect()
        }
    }
}

/// Distributes tab indices over at most two rows. The first row is filled up
/// to the available width and the remainder flows into the second row.
pub fn split_tabs_into_rows(
    tabs: &[VideoTab],
    available_width: f32,
    playing_video_id: Option<&str>,
    is_video_playing: bool,
) -> (Vec<usize>, Vec<usize>) {
    let widths: Vec<f32> = tabs
        .iter()
        .map(|tab| {
            let is_playing = is_video_playing
                && !tab.video_id.is_empty()
                && playing_video_id == Some(tab.video_id.as_str());
            estimate_tab_width(&tab.title, is_playing)
        })
        .collect();
    split_tabs_into_rows_with_widths(&widths, available_width)
}


pub fn view_header_bar<'a, Message: Clone + 'static>(
    search_query: &'a str,
    search_bar_width: f32,
    is_search_focused: bool,
    search_focus_glow: f32,
    is_incognito: bool,
    _suggestions: &'a [String],
    _show_suggestions: bool,
    _power_profile: PowerProfile,
    is_authenticated: bool,
    user_name: Option<&'a str>,
    user_avatar_handle: Option<&'a iced::widget::image::Handle>,
    profile_expand: f32,
    is_subscriptions: bool,
    is_history: bool,
    is_downloads: bool,
    is_home: bool,
    tabs: &'a [VideoTab],
    active_tab_idx: Option<usize>,
    hovered_tab_idx: Option<usize>,
    dragging_tab_idx: Option<usize>,
    playing_video_id: Option<&'a str>,
    is_video_playing: bool,
    newly_opened_tab: Option<(usize, f32)>,
    shaking_tab: Option<(usize, f32)>,
    window_width: f32,
    tabs_scroll_x: f32,
    tabs_max_scroll_x: f32,
    tabs_first_row_width: f32,
    tab_two_rows: bool,
    tab_two_rows_progress: f32,
    custom_titlebar: bool,
    is_maximized: bool,
    on_search_input: impl Fn(String) -> Message + 'static,
    on_search_submit: Message,
    on_search_hover: impl Fn(bool) -> Message + Copy + 'static,
    _on_select_suggestion: impl Fn(String) -> Message + 'static,
    on_go_home: Message,
    on_go_back: Message,
    on_open_subscriptions: Message,
    on_open_history: Message,
    on_open_downloads: Message,
    on_toggle_login_modal: Message,
    on_profile_hover: impl Fn(bool) -> Message + Copy + 'static,
    on_reload: Message,
    on_select_tab: impl Fn(usize) -> Message + Copy + 'static,
    on_tab_press: impl Fn(usize) -> Message + Copy + 'static,
    on_close_tab: impl Fn(usize) -> Message + Copy + 'static,
    on_hover_tab: impl Fn(usize, bool) -> Message + Copy + 'static,
    on_scroll_tabs: impl Fn(iced::widget::scrollable::Viewport) -> Message + Copy + 'static,
    on_scroll_tabs_first_row: impl Fn(iced::widget::scrollable::Viewport) -> Message + Copy + 'static,
    on_scroll_tabs_left: Message,
    on_scroll_tabs_right: Message,
    on_header_drag: Message,
    on_header_menu: Message,
    on_minimize_window: Message,
    on_maximize_window: Message,
    on_close_window: Message,
) -> Element<'a, Message> {
    let fitts_top = custom_titlebar && is_maximized;
    let two_rows_active =
        (tab_two_rows || tab_two_rows_progress > 0.001) && !tabs.is_empty();
    let tab_height = tab_pill_height(custom_titlebar, is_maximized);
    let animated_progress = if two_rows_active {
        tab_two_rows_progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let header_total_height = header_height(custom_titlebar, is_maximized, animated_progress);

    // 1. Left section: Back, Home button (with uniform active styling)
    let back_btn = button(icon_back(18.0))
        .style(ghost_button)
        .padding([7, 10])
        .on_press(on_go_back);

    let home_btn = nav_tab_button(icon_home(16.0), is_home, on_go_home);

    let left_section = container(
        row![back_btn, home_btn]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(56.0))
    .align_y(iced::alignment::Vertical::Center);

    // 2. Suscripciones (icon-only) + Historial + Descargas + Search Bar
    let subs_btn = nav_tab_button(icon_subscriptions(16.0), is_subscriptions, on_open_subscriptions);
    let history_btn = nav_tab_button(icon_history(16.0), is_history, on_open_history);
    let downloads_btn = nav_tab_button(icon_buffer(16.0), is_downloads, on_open_downloads);

    let search_placeholder = if is_search_focused || search_bar_width > 240.0 || !search_query.is_empty() {
        "Buscar o pegar enlace..."
    } else {
        "Buscar..."
    };

    let clear_search_msg = on_search_input(String::new());
    let has_search_text = !search_query.is_empty();

    let search_input_widget = text_input(search_placeholder, search_query)
        .id(iced::widget::text_input::Id::new("main_search_input"))
        .on_input(on_search_input)
        .on_submit(on_search_submit.clone())
        .style(animated_search_input(search_focus_glow))
        .padding(iced::Padding {
            top: 7.0,
            right: if has_search_text { 30.0 } else { 12.0 },
            bottom: 7.0,
            left: 12.0,
        })
        .width(Length::Fixed(search_bar_width));

    let search_field: Element<'a, Message> = if has_search_text {
        let clear_btn = button(icon_close(12.0))
            .style(ghost_button)
            .padding([4, 6])
            .on_press(clear_search_msg);
        let clear_overlay = container(clear_btn)
            .width(Length::Fixed(search_bar_width))
            .height(Length::Fill)
            .padding(iced::Padding {
                top: 0.0,
                right: 4.0,
                bottom: 0.0,
                left: 0.0,
            })
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Center);
        stack![search_input_widget, clear_overlay].into()
    } else {
        search_input_widget.into()
    };

    let search_btn = button(icon_search(14.0))
        .style(secondary_button)
        .padding([7, 10])
        .on_press(on_search_submit);

    let search_bar_compound = mouse_area(
        row![search_field, search_btn]
            .spacing(4)
            .align_y(Alignment::Center)
    )
    .on_enter(on_search_hover(true))
    .on_exit(on_search_hover(false));

    let search_container = container(
        row![subs_btn, history_btn, downloads_btn, search_bar_compound]
            .spacing(4)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(56.0))
    .align_y(iced::alignment::Vertical::Center);

    // 3. Center/Horizontal Tabs section: Pestañas ergonómicas estilo Firefox (38-44px alto, clic completo)
    let glow_phase = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        % 2200) as f32
        / 2200.0;

    let mut tab_pills: Vec<Option<Element<'a, Message>>> = Vec::with_capacity(tabs.len());

    let available_tabs_width = if two_rows_active && tabs_first_row_width > 1.0 {
        tabs_first_row_width
    } else {
        tabs_available_width(
            window_width,
            search_bar_width,
            is_authenticated,
            user_name,
            is_incognito,
            custom_titlebar,
        )
    };

    let base_tab_widths: Vec<f32> = tabs
        .iter()
        .map(|tab| {
            let is_playing = is_video_playing
                && !tab.video_id.is_empty()
                && playing_video_id == Some(tab.video_id.as_str());
            estimate_tab_width(&tab.title, is_playing)
        })
        .collect();

    let (row0_indices, row1_indices) = if two_rows_active {
        split_tabs_into_rows_with_widths(&base_tab_widths, available_tabs_width)
    } else {
        ((0..tabs.len()).collect::<Vec<_>>(), Vec::new())
    };

    let row_total_width = |indices: &[usize], widths: &[f32]| -> f32 {
        indices
            .iter()
            .enumerate()
            .map(|(n, idx)| widths.get(*idx).copied().unwrap_or(0.0) + if n > 0 { 6.0 } else { 0.0 })
            .sum()
    };

    // In two-row mode the first row is stretched/shrunk to use the whole
    // available width. Once it is saturated, the second row uses exactly the
    // same tab width as the first row.
    let mut render_widths = base_tab_widths.clone();
    if two_rows_active {
        let count = row0_indices.len();
        if count > 0 {
            let gaps = 6.0 * (count.saturating_sub(1)) as f32;
            let uniform = ((available_tabs_width - gaps).max(0.0) / count as f32)
                .max(MIN_TAB_WIDTH);
            for idx in row0_indices.iter().chain(row1_indices.iter()) {
                render_widths[*idx] = uniform;
            }
        }
    }

    for (idx, tab) in tabs.iter().enumerate() {
        let is_active = active_tab_idx == Some(idx);
        let is_hovered = hovered_tab_idx == Some(idx);
        let is_dragging_this = dragging_tab_idx == Some(idx);
        let is_playing_this_tab =
            is_video_playing && !tab.video_id.is_empty() && playing_video_id == Some(tab.video_id.as_str());
        let open_elapsed = newly_opened_tab.and_then(|(n_idx, el)| if n_idx == idx { Some(el) } else { None });
        let is_newly_opened = open_elapsed.is_some();
        let shake_elapsed = shaking_tab.and_then(|(s_idx, el)| if s_idx == idx { Some(el) } else { None });

        let tab_title = tab_display_title(&tab.title);
        let est_this_tab_w = render_widths
            .get(idx)
            .copied()
            .unwrap_or_else(|| estimate_tab_width(&tab.title, is_playing_this_tab));

        let text_color = if is_active || is_hovered || is_playing_this_tab || is_dragging_this {
            iced::Color::WHITE
        } else {
            COLOR_TEXT_PRIMARY
        };

        let label_content: Element<'a, Message> = if is_playing_this_tab {
            row![
                icon_play(11.5),
                text(tab_title)
                    .size(12.5)
                    .wrapping(text::Wrapping::None)
                    .color(text_color),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        } else {
            text(tab_title)
                .size(12.5)
                .wrapping(text::Wrapping::None)
                .color(text_color)
                .into()
        };

        let tab_body = container(label_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true)
            .align_y(iced::alignment::Vertical::Center)
            .padding(iced::Padding {
                top: if fitts_top { 4.0 } else { 0.0 },
                bottom: 0.0,
                left: 12.0,
                right: 4.0,
            });

        let close_btn = container(
            button(
                container(icon_close(11.0))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(tab_close_button)
            .on_press(on_close_tab(idx)),
        )
        .height(Length::Fill)
        .padding(iced::Padding {
            top: if fitts_top { 4.0 } else { 0.0 },
            bottom: 0.0,
            left: 2.0,
            right: 6.0,
        })
        .align_y(iced::alignment::Vertical::Center);

        let (shake_offset, border_color, border_width) = if is_dragging_this {
            (0.0, iced::Color::from_rgb8(0x3e, 0xa6, 0xff), 2.0)
        } else if let Some(el) = shake_elapsed {
            let decay = (1.0 - el / 0.6).clamp(0.0, 1.0);
            let offset = (el * 38.0).sin() * 5.0 * decay;
            let c = iced::Color::from_rgba(0.9, 0.3, 0.3, 0.2 + 0.8 * decay);
            (offset, c, 1.5)
        } else if is_playing_this_tab {
            (0.0, iced::Color::TRANSPARENT, 0.0)
        } else if is_active {
            (0.0, iced::Color::from_rgb8(0xff, 0x3b, 0x3b), 1.5)
        } else if is_newly_opened {
            (0.0, iced::Color::from_rgb8(0xff, 0x55, 0x55), 1.5)
        } else if is_hovered {
            (0.0, iced::Color::from_rgb8(0x52, 0x52, 0x5a), 1.0)
        } else {
            (0.0, color_border(), 1.0)
        };

        let pad_l = shake_offset.max(0.0);
        let pad_r = (-shake_offset).max(0.0);
        let tab_radius = if fitts_top {
            iced::border::Radius {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: 8.0,
                bottom_left: 8.0,
            }
        } else {
            iced::border::Radius::from(8.0)
        };

        let inner_pill = container(
            row![
                tab_body,
                close_btn,
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .spacing(0),
        )
        .width(Length::Fixed(est_this_tab_w))
        .height(Length::Fixed(tab_height))
        .style(move |_t| container::Style {
            background: Some(if is_dragging_this {
                iced::Color::from_rgb8(0x22, 0x27, 0x38).into()
            } else if is_active {
                if is_hovered {
                    iced::Color::from_rgb8(0xd9, 0x11, 0x11).into()
                } else {
                    iced::Color::from_rgb8(0xcc, 0x00, 0x00).into()
                }
            } else if is_playing_this_tab {
                if is_hovered {
                    iced::Color::from_rgb8(0x3a, 0x16, 0x16).into()
                } else {
                    iced::Color::from_rgb8(0x2b, 0x10, 0x10).into()
                }
            } else if is_newly_opened {
                iced::Color::from_rgb8(0x44, 0x11, 0x11).into()
            } else if is_hovered {
                iced::Color::from_rgb8(0x28, 0x28, 0x2e).into()
            } else {
                iced::Color::from_rgb8(0x1a, 0x1a, 0x1e).into()
            }),
            border: iced::Border {
                color: border_color,
                width: border_width,
                radius: tab_radius,
            },
            ..container::Style::default()
        })
        .padding(iced::Padding {
            top: 0.0,
            bottom: 0.0,
            left: pad_l,
            right: pad_r,
        });

        let mut tab_container: container::Container<'a, Message> = if is_playing_this_tab {
            let glow_canvas = canvas(PlayingTabGlowBorder {
                phase: glow_phase,
                is_active_tab: is_active,
            })
            .width(Length::Fill)
            .height(Length::Fill);

            container(stack![inner_pill, glow_canvas])
                .width(Length::Fixed(est_this_tab_w))
                .height(Length::Fixed(tab_height))
        } else {
            inner_pill
        };

        // Firefox-style slide-in expansion from left to right when a tab is newly opened (220ms cubic ease-out)
        if let Some(el) = open_elapsed {
            if el < 0.22 {
                let t = (el / 0.22).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - t).powi(3);
                let target_w = est_this_tab_w;
                tab_container = tab_container
                    .width(Length::Fixed((target_w * ease).max(2.0)))
                    .clip(true);
            }
        }

        let tab_pill = mouse_area(tab_container)
            .interaction(if is_dragging_this {
                iced::mouse::Interaction::Grabbing
            } else {
                iced::mouse::Interaction::Pointer
            })
            .on_enter(on_hover_tab(idx, true))
            .on_exit(on_hover_tab(idx, false))
            .on_press(on_tab_press(idx))
            .on_release(on_select_tab(idx))
            .on_middle_press(on_close_tab(idx));

        tab_pills.push(Some(tab_pill.into()));
    }

    let row_width = |indices: &[usize]| -> f32 {
        row_total_width(indices, &render_widths)
    };
    let row0_width = row_width(&row0_indices);
    let row1_width = row_width(&row1_indices);
    let second_row_target = !row1_indices.is_empty();
    let second_row_visible = two_rows_active && (second_row_target || animated_progress > 0.001);
    // Smoothstep keeps the second row expanding/contracting softly.
    let eased = animated_progress * animated_progress * (3.0 - 2.0 * animated_progress);
    let second_row_height = if second_row_visible { tab_height * eased } else { 0.0 };
    let second_row_gap = if second_row_visible { 6.0 * eased } else { 0.0 };
    let second_row_available = (window_width - 24.0).max(80.0);
    let overflow_content_width = if two_rows_active { row1_width } else { row0_width };
    let overflow_available_width = if two_rows_active {
        second_row_available
    } else {
        available_tabs_width
    };
    let heuristic_max_scroll = (overflow_content_width - overflow_available_width).max(0.0);
    // Use the larger of the measured offset and the estimate so new tabs
    // immediately make the overflow arrow appear, while scroll_by() keeps the
    // actual scrolling clamped to the real content bounds.
    let effective_max_scroll = tabs_max_scroll_x.max(heuristic_max_scroll);
    let clamped_scroll_x = tabs_scroll_x.clamp(0.0, effective_max_scroll);

    let has_overflow = effective_max_scroll > 8.0;
    let can_scroll_left = has_overflow && clamped_scroll_x > 4.0;
    let can_scroll_right = has_overflow && (clamped_scroll_x + 6.0) < effective_max_scroll;

    let tabs_align_y = iced::alignment::Vertical::Top;
    let tabs_top_padding = if fitts_top {
        0.0
    } else {
        ((56.0 - tab_height) / 2.0).max(0.0)
    };

    let mut row0 = row![].spacing(6).align_y(tabs_align_y);
    for idx in &row0_indices {
        if let Some(pill) = tab_pills.get_mut(*idx).and_then(|p| p.take()) {
            row0 = row0.push(pill);
        }
    }

    let mut row1 = row![].spacing(6).align_y(tabs_align_y);
    for idx in &row1_indices {
        if let Some(pill) = tab_pills.get_mut(*idx).and_then(|p| p.take()) {
            row1 = row1.push(pill);
        }
    }

    let scroll_btn_style = |_t: &Theme, status: button::Status| match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(iced::Color::from_rgba(0.30, 0.09, 0.09, 0.98).into()),
            border: iced::border::rounded(9)
                .color(iced::Color::from_rgb8(0xd9, 0x2a, 0x2a))
                .width(1.2),
            text_color: iced::Color::WHITE,
            shadow: iced::Shadow {
                color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.55),
                offset: iced::Vector::new(0.0, 2.0),
                blur_radius: 8.0,
            },
            ..button::Style::default()
        },
        _ => button::Style {
            background: Some(iced::Color::from_rgba(0.07, 0.07, 0.08, 0.96).into()),
            border: iced::border::rounded(9).color(COLOR_BORDER).width(1.0),
            text_color: iced::Color::WHITE,
            shadow: iced::Shadow {
                color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.40),
                offset: iced::Vector::new(0.0, 2.0),
                blur_radius: 6.0,
            },
            ..button::Style::default()
        },
    };

    // Top row: in two-row mode row 0 is completely static. In single-row mode
    // the old scrollable strip (with its overflow arrows) is preserved.
    let tabs_section: Element<'a, Message> = if two_rows_active {
        let first_row_scroll = iced::widget::scrollable(row0)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new()
                    .width(0.0)
                    .scroller_width(0.0),
            ))
            .style(|_t, _s| iced::widget::scrollable::Style {
                container: container::Style::default(),
                vertical_rail: iced::widget::scrollable::Rail {
                    background: None,
                    border: iced::border::rounded(0),
                    scroller: iced::widget::scrollable::Scroller {
                        color: iced::Color::TRANSPARENT,
                        border: iced::border::rounded(0),
                    },
                },
                horizontal_rail: iced::widget::scrollable::Rail {
                    background: None,
                    border: iced::border::rounded(0),
                    scroller: iced::widget::scrollable::Scroller {
                        color: iced::Color::TRANSPARENT,
                        border: iced::border::rounded(0),
                    },
                },
                gap: None,
            })
            .id(iced::widget::scrollable::Id::new("tabs_first_row"))
            .on_scroll(on_scroll_tabs_first_row);

        container(first_row_scroll)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(iced::Padding {
                top: tabs_top_padding,
                bottom: 0.0,
                left: 0.0,
                right: 0.0,
            })
            .align_x(iced::alignment::Horizontal::Left)
            .align_y(iced::alignment::Vertical::Top)
            .into()
    } else {
        let free_drag_space: Element<'a, Message> = mouse_area(
            Space::new(Length::Fill, Length::Fill),
        )
        .on_press(on_header_drag.clone())
        .on_right_press(on_header_menu.clone())
        .into();

        let single_scroll = iced::widget::scrollable(row0)
            .width(Length::Fill)
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new()
                    .width(0.0)
                    .scroller_width(0.0),
            ))
            .style(|_t, _s| iced::widget::scrollable::Style {
                container: container::Style::default(),
                vertical_rail: iced::widget::scrollable::Rail {
                    background: None,
                    border: iced::border::rounded(0),
                    scroller: iced::widget::scrollable::Scroller {
                        color: iced::Color::TRANSPARENT,
                        border: iced::border::rounded(0),
                    },
                },
                horizontal_rail: iced::widget::scrollable::Rail {
                    background: None,
                    border: iced::border::rounded(0),
                    scroller: iced::widget::scrollable::Scroller {
                        color: iced::Color::TRANSPARENT,
                        border: iced::border::rounded(0),
                    },
                },
                gap: None,
            })
            .id(iced::widget::scrollable::Id::new("tabs_scrollable"))
            .on_scroll(on_scroll_tabs);

        let base_row: Element<'a, Message> = if has_overflow {
            container(single_scroll)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding {
                    top: tabs_top_padding,
                    bottom: 0.0,
                    left: 0.0,
                    right: 0.0,
                })
                .align_y(iced::alignment::Vertical::Top)
                .into()
        } else {
            row![
                container(single_scroll)
                    .width(Length::Fixed(row0_width.max(1.0)))
                    .height(Length::Fill)
                    .padding(iced::Padding {
                        top: tabs_top_padding,
                        bottom: 0.0,
                        left: 0.0,
                        right: 0.0,
                    })
                    .align_y(iced::alignment::Vertical::Top),
                free_drag_space,
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };

        let mut layers: Vec<Element<'a, Message>> = vec![base_row];
        let arrow_height = (tab_height - 4.0).clamp(30.0, 54.0);

        if can_scroll_left {
            let left_btn = button(
                container(icon_chevron_left(16.0))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(arrow_height))
            .padding(0)
            .style(scroll_btn_style)
            .on_press(on_scroll_tabs_left.clone());

            layers.push(
                container(left_btn)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(iced::Padding {
                        top: tabs_top_padding,
                        bottom: 0.0,
                        left: 3.0,
                        right: 0.0,
                    })
                    .align_x(iced::alignment::Horizontal::Left)
                    .align_y(iced::alignment::Vertical::Top)
                    .into(),
            );
        }

        if can_scroll_right {
            let right_btn = button(
                container(icon_chevron_right(16.0))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(arrow_height))
            .padding(0)
            .style(scroll_btn_style)
            .on_press(on_scroll_tabs_right.clone());

            layers.push(
                container(right_btn)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(iced::Padding {
                        top: tabs_top_padding,
                        bottom: 0.0,
                        left: 0.0,
                        right: 3.0,
                    })
                    .align_x(iced::alignment::Horizontal::Right)
                    .align_y(iced::alignment::Vertical::Top)
                    .into(),
            );
        }

        stack(layers).width(Length::Fill).height(Length::Fill).into()
    };

    // Second tab row: it is a separate full-width layer so it can use the
    // space under the navigation, search and right-side header controls.
    let second_row_layer: Option<Element<'a, Message>> =
        if two_rows_active && (second_row_target || animated_progress > 0.001) {
            let row1_content: Element<'a, Message> = if second_row_target {
                row1.into()
            } else {
                Space::new(Length::Fill, Length::Fill).into()
            };

            let row1_scroll = iced::widget::scrollable(row1_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .direction(iced::widget::scrollable::Direction::Horizontal(
                    iced::widget::scrollable::Scrollbar::new()
                        .width(0.0)
                        .scroller_width(0.0),
                ))
                .style(|_t, _s| iced::widget::scrollable::Style {
                    container: container::Style::default(),
                    vertical_rail: iced::widget::scrollable::Rail {
                        background: None,
                        border: iced::border::rounded(0),
                        scroller: iced::widget::scrollable::Scroller {
                            color: iced::Color::TRANSPARENT,
                            border: iced::border::rounded(0),
                        },
                    },
                    horizontal_rail: iced::widget::scrollable::Rail {
                        background: None,
                        border: iced::border::rounded(0),
                        scroller: iced::widget::scrollable::Scroller {
                            color: iced::Color::TRANSPARENT,
                            border: iced::border::rounded(0),
                        },
                    },
                    gap: None,
                })
                .id(iced::widget::scrollable::Id::new("tabs_scrollable"))
                .on_scroll(on_scroll_tabs);

            let mut row1_layers: Vec<Element<'a, Message>> =
                vec![container(row1_scroll).width(Length::Fill).height(Length::Fill).into()];
            let arrow_height = (second_row_height - 4.0).clamp(0.0, 54.0);

            if second_row_height > 22.0 {
                if can_scroll_left {
                    let left_btn = button(
                        container(icon_chevron_left(16.0))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_x(iced::alignment::Horizontal::Center)
                            .align_y(iced::alignment::Vertical::Center),
                    )
                    .width(Length::Fixed(30.0))
                    .height(Length::Fixed(arrow_height))
                    .padding(0)
                    .style(scroll_btn_style)
                    .on_press(on_scroll_tabs_left.clone());

                    row1_layers.push(
                        container(left_btn)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_x(iced::alignment::Horizontal::Left)
                            .align_y(iced::alignment::Vertical::Center)
                            .into(),
                    );
                }

                if can_scroll_right {
                    let right_btn = button(
                        container(icon_chevron_right(16.0))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_x(iced::alignment::Horizontal::Center)
                            .align_y(iced::alignment::Vertical::Center),
                    )
                    .width(Length::Fixed(30.0))
                    .height(Length::Fixed(arrow_height))
                    .padding(0)
                    .style(scroll_btn_style)
                    .on_press(on_scroll_tabs_right.clone());

                    row1_layers.push(
                        container(right_btn)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_x(iced::alignment::Horizontal::Right)
                            .align_y(iced::alignment::Vertical::Center)
                            .into(),
                    );
                }
            }

            let row1_stack = stack(row1_layers)
                .width(Length::Fill)
                .height(Length::Fill);
            let row1_clip = container(row1_stack)
                .width(Length::Fill)
                .height(Length::Fixed(second_row_height.max(0.0)))
                .clip(true)
                .align_y(iced::alignment::Vertical::Top);

            let row1_top = tabs_top_padding + tab_height + second_row_gap;
            Some(
                container(row1_clip)
                    .width(Length::Fill)
                    .height(Length::Fixed(header_total_height))
                    .padding(iced::Padding {
                        top: row1_top,
                        bottom: 0.0,
                        left: 12.0,
                        right: 12.0,
                    })
                    .align_y(iced::alignment::Vertical::Top)
                    .into(),
            )
        } else {
            None
        };

    // 4. Right section: Account, Reload & CSD Window Controls (Minimize, Maximize/Restore, Close)
    let auth_btn: Element<'a, Message> = if is_authenticated {
        let avatar_el: Element<'a, Message> = if let Some(handle) = user_avatar_handle {
            container(
                image(handle.clone())
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(24.0))
                    .content_fit(iced::ContentFit::Cover),
            )
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .style(|_t| container::Style {
                border: iced::border::rounded(12).color(COLOR_BORDER_FOCUS).width(1.5),
                ..container::Style::default()
            })
            .into()
        } else if let Some(name) = user_name {
            view_avatar_badge(name, 24.0, 11.0).into()
        } else {
            icon_user(16.0)
        };

        // Animate the pill from avatar-only to avatar + full name.
        let expand = profile_expand.clamp(0.0, 1.0);
        let name_width = user_name
            .map(|name| (name.chars().count() as f32 * 8.0).clamp(32.0, 200.0))
            .unwrap_or(0.0);
        let collapsed_width = 28.0;
        let expanded_width = 28.0 + 8.0 + name_width;
        let pill_width = collapsed_width + (expanded_width - collapsed_width) * expand;
        let name_alpha = expand.powf(1.35);

        let mut profile_row = row![avatar_el].spacing(8).align_y(Alignment::Center);
        if let Some(name) = user_name {
            profile_row = profile_row.push(
                text(name)
                    .size(13)
                    .color(Color {
                        a: name_alpha,
                        ..COLOR_TEXT_PRIMARY
                    }),
            );
        }

        let profile_content = container(profile_row)
            .width(Length::Fixed((pill_width - 4.0).max(24.0)))
            .height(Length::Fixed(24.0))
            .clip(true)
            .align_x(iced::alignment::Horizontal::Left)
            .align_y(iced::alignment::Vertical::Center);

        let profile_btn = button(profile_content)
            .style(secondary_button)
            .padding([2, 2])
            .width(Length::Fixed(pill_width))
            .on_press(on_toggle_login_modal.clone());

        mouse_area(profile_btn)
            .on_enter(on_profile_hover(true))
            .on_exit(on_profile_hover(false))
            .into()
    } else {
        button(
            row![icon_user_dark(14.0), text("Iniciar Sesión").size(12)]
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .style(primary_button)
        .padding([6, 12])
        .on_press(on_toggle_login_modal.clone())
        .into()
    };

    let incognito_badge: Option<Element<'a, Message>> = if is_incognito {
        Some(
            button(
                row![
                    icon_incognito(14.0),
                    text("Incógnito").size(11).color(Color::from_rgb(0.85, 0.85, 0.85)),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .style(|_t, _s| button::Style {
                background: Some(Color::from_rgba(0.25, 0.25, 0.30, 0.85).into()),
                border: iced::border::rounded(14).color(Color::from_rgb(0.45, 0.50, 0.60)).width(1.0),
                ..button::Style::default()
            })
            .padding([4, 8])
            .on_press(on_toggle_login_modal)
            .into(),
        )
    } else {
        None
    };

    let reload_btn = button(icon_reload(16.0))
        .style(ghost_button)
        .padding([6, 8])
        .on_press(on_reload);

    let mut right_row = row![].spacing(8).align_y(Alignment::Center);
    if let Some(badge) = incognito_badge {
        right_row = right_row.push(badge);
    }
    right_row = right_row.push(auth_btn).push(reload_btn);

    let reserved_name_width = user_name
        .map(|name| (name.chars().count() as f32 * 8.0).clamp(32.0, 200.0))
        .unwrap_or(0.0);
    let profile_reserved_width = if is_authenticated {
        28.0 + 8.0 + reserved_name_width
    } else {
        140.0
    };
    let right_reserved_width = profile_reserved_width
        + 8.0
        + 32.0
        + if is_incognito { 8.0 + 96.0 } else { 0.0 };

    let right_tools = container(right_row)
        .width(Length::Fixed(right_reserved_width))
        .height(Length::Fixed(56.0))
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Center);

    let mut main_header_row = row![
        Space::with_width(Length::Fixed(12.0)),
        left_section,
        Space::with_width(Length::Fixed(6.0)),
        search_container,
        Space::with_width(Length::Fixed(8.0)),
        container(tabs_section).width(Length::Fill).height(Length::Fill),
        Space::with_width(Length::Fixed(8.0)),
        right_tools,
    ]
    .height(Length::Fixed(56.0))
    .align_y(Alignment::Start);

    if custom_titlebar {
        let win_btn_h = if fitts_top { 44.0 } else { 36.0 };
        let win_btn_w = if fitts_top { 44.0 } else { 40.0 };

        let min_btn = button(
            container(icon_win_minimize(13.0))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center),
        )
        .width(Length::Fixed(win_btn_w))
        .height(Length::Fixed(win_btn_h))
        .padding(0)
        .style(window_control_button(fitts_top))
        .on_press(on_minimize_window);

        let max_icon = if is_maximized {
            icon_win_restore(13.0)
        } else {
            icon_win_maximize(13.0)
        };

        let max_btn = button(
            container(max_icon)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center),
        )
        .width(Length::Fixed(win_btn_w))
        .height(Length::Fixed(win_btn_h))
        .padding(0)
        .style(window_control_button(fitts_top))
        .on_press(on_maximize_window);

        let close_btn = button(
            container(icon_win_close(13.0))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center),
        )
        .width(Length::Fixed(if fitts_top { 46.0 } else { 40.0 }))
        .height(Length::Fixed(win_btn_h))
        .padding(0)
        .style(window_close_button(fitts_top))
        .on_press(on_close_window);

        let win_controls = container(
            row![min_btn, max_btn, close_btn]
                .spacing(if fitts_top { 0 } else { 2 })
                .align_y(Alignment::Center),
        )
        .height(Length::Fixed(56.0))
        .padding(iced::Padding {
            top: 0.0,
            bottom: 0.0,
            left: 8.0,
            right: if fitts_top { 0.0 } else { 8.0 },
        })
        .align_y(if fitts_top {
            iced::alignment::Vertical::Top
        } else {
            iced::alignment::Vertical::Center
        });

        main_header_row = main_header_row.push(win_controls);
    } else {
        main_header_row = main_header_row.push(Space::with_width(Length::Fixed(14.0)));
    }

    let header_bg = container(Space::new(Length::Fill, Length::Fill))
        .style(|_t| container::Style {
            background: Some(color_bg().into()),
            border: iced::border::color(color_border()).width(1.0),
            ..container::Style::default()
        })
        .height(Length::Fixed(header_total_height))
        .width(Length::Fill);

    let top_row_layer = container(main_header_row)
        .width(Length::Fill)
        .height(Length::Fixed(56.0))
        .align_y(iced::alignment::Vertical::Top);

    let mut header_layers: Vec<Element<'a, Message>> =
        vec![header_bg.into(), top_row_layer.into()];
    if let Some(layer) = second_row_layer {
        header_layers.push(layer);
    }

    let header_box = stack(header_layers)
        .width(Length::Fill)
        .height(Length::Fixed(header_total_height));

    if custom_titlebar {
        mouse_area(header_box)
            .on_press(on_header_drag)
            .on_right_press(on_header_menu)
            .into()
    } else {
        header_box.into()
    }
}

pub fn view_suggestions_overlay<'a, Message: Clone + 'static>(
    suggestions: &'a [String],
    search_bar_width: f32,
    header_height: f32,
    on_select_suggestion: impl Fn(String) -> Message + 'static,
) -> Element<'a, Message> {
    let mut sugg_list = column![].spacing(4);
    for s in suggestions.iter().take(6) {
        let s_clone = s.clone();
        let item_btn = button(
            row![icon_search(13.0), text(s).size(13).color(COLOR_TEXT_PRIMARY)]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .style(ghost_button)
        .width(Length::Fill)
        .on_press(on_select_suggestion(s_clone));
        sugg_list = sugg_list.push(item_btn);
    }

    let dropdown = container(sugg_list)
        .style(card_container)
        .padding(8)
        .width(Length::Fixed(search_bar_width.max(260.0)));

    container(
        column![
            Space::with_height(Length::Fixed(header_height)),
            row![
                Space::with_width(Length::Fixed(168.0)),
                dropdown,
                Space::with_width(Length::Fill),
            ],
        ],
    )
    .width(Length::Fill)
    .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Playback,
    Appearance,
    System,
    Storage,
    Account,
}

impl SettingsCategory {
    pub fn label(&self) -> &'static str {
        match self {
            SettingsCategory::Playback => "Reproducción",
            SettingsCategory::Appearance => "Apariencia",
            SettingsCategory::System => "Sistema",
            SettingsCategory::Storage => "Almacenamiento",
            SettingsCategory::Account => "Cuenta",
        }
    }
}

pub fn render_toggle_switch<'a, Message: Clone + 'static>(
    enabled: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    let track_bg = if enabled {
        iced::Color::from_rgb8(0xcc, 0x00, 0x00)
    } else {
        iced::Color::from_rgb8(0x38, 0x38, 0x40)
    };
    let thumb = container(Space::with_width(Length::Fixed(0.0)))
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(|_t| container::Style {
            background: Some(iced::Color::WHITE.into()),
            border: iced::border::rounded(8),
            ..container::Style::default()
        });

    let left_spacer: Element<'a, Message> = if enabled {
        Space::with_width(Length::Fixed(18.0)).into()
    } else {
        Space::with_width(Length::Fixed(0.0)).into()
    };
    let right_spacer: Element<'a, Message> = if !enabled {
        Space::with_width(Length::Fixed(18.0)).into()
    } else {
        Space::with_width(Length::Fixed(0.0)).into()
    };

    let switch_pill = container(
        row![
            left_spacer,
            thumb,
            right_spacer,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fixed(42.0))
    .height(Length::Fixed(22.0))
    .padding([3, 4])
    .style(move |_t| container::Style {
        background: Some(track_bg.into()),
        border: iced::border::rounded(11),
        ..container::Style::default()
    });

    button(switch_pill)
        .style(ghost_button)
        .padding(0)
        .on_press(on_toggle)
        .into()
}

pub fn view_auth_modal<'a, Message: Clone + 'static>(
    selected_category: SettingsCategory,
    on_select_category: impl Fn(SettingsCategory) -> Message + Copy + 'static,
    raw_cookie_input: &'a str,
    status_msg: &'a str,
    user_name: Option<&'a str>,
    user_avatar_handle: Option<&'a iced::widget::image::Handle>,
    current_res: PreferredResolution,
    current_codec: PreferredCodec,
    current_audio_lang: PreferredAudioLanguage,
    current_card_style: crate::config::CardStyle,
    current_columns: crate::config::GridColumnsConfig,
    current_theme: crate::config::AppTheme,
    custom_titlebar: bool,
    tab_two_rows: bool,
    show_subscriptions_sidebar: bool,
    incognito_mode: bool,
    auto_pip_on_unfocus: bool,
    full_buffer_tabs: bool,
    close_to_tray: bool,
    max_cache_size_bytes: u64,
    current_cache_size_bytes: u64,
    on_cookie_input: impl Fn(String) -> Message + 'static,
    on_save_raw_cookie: Message,
    on_open_browser_login: Message,
    on_sync_browser_session: Message,
    on_import_firefox: Message,
    on_import_chrome: Message,
    on_logout: Message,
    on_open_subscriptions: Message,
    on_open_history: Message,
    on_open_playlists: Message,
    on_select_res: impl Fn(PreferredResolution) -> Message + Copy + 'static,
    on_select_codec: impl Fn(PreferredCodec) -> Message + Copy + 'static,
    on_select_audio_lang: impl Fn(PreferredAudioLanguage) -> Message + Copy + 'static,
    on_select_card_style: impl Fn(crate::config::CardStyle) -> Message + Copy + 'static,
    on_select_home_columns: impl Fn(crate::config::GridColumnsConfig) -> Message + Copy + 'static,
    on_select_theme: impl Fn(crate::config::AppTheme) -> Message + Copy + 'static,
    on_toggle_custom_titlebar: Message,
    on_toggle_tab_two_rows: Message,
    on_toggle_subscriptions_sidebar: Message,
    on_toggle_incognito: Message,
    on_toggle_auto_pip: Message,
    on_toggle_full_buffer_tabs: Message,
    on_toggle_close_to_tray: Message,
    on_change_cache_limit: impl Fn(usize) -> Message + Copy + 'static,
    on_clear_cache: Message,
    on_modal_click_trap: Message,
    on_close_modal: Message,
    anim_progress: f32,
    win_w: f32,
    win_h: f32,
    header_h: f32,
) -> Element<'a, Message> {
    // 1. Profile Header Banner
    let display_name = user_name.unwrap_or("Usuario de YouTube");
    let avatar_widget: Element<'a, Message> = if let Some(handle) = user_avatar_handle {
        container(
            image(handle.clone())
                .width(Length::Fixed(40.0))
                .height(Length::Fixed(40.0))
                .content_fit(iced::ContentFit::Cover),
        )
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
        .style(|_t| container::Style {
            border: iced::border::rounded(20).color(COLOR_BORDER_FOCUS).width(2.0),
            ..container::Style::default()
        })
        .into()
    } else if user_name.is_some() {
        view_avatar_badge(display_name, 40.0, 16.0).into()
    } else {
        container(icon_user(20.0))
            .width(Length::Fixed(40.0))
            .height(Length::Fixed(40.0))
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgb8(0x28, 0x28, 0x28).into()),
                border: iced::border::rounded(20).color(COLOR_BORDER).width(1.0),
                ..container::Style::default()
            })
            .into()
    };

    let is_authenticated = status_msg.starts_with("[OK]");
    let profile_header = row![
        avatar_widget,
        column![
            text(display_name).size(15).color(COLOR_TEXT_PRIMARY),
            text(if is_authenticated {
                "Sesión activa • Recomendaciones e Historial sincronizados"
            } else {
                "Modo Invitado • Inicia sesión para sincronizar tu cuenta"
            })
            .size(11)
            .color(if is_authenticated {
                COLOR_BORDER_FOCUS
            } else {
                COLOR_TEXT_SECONDARY
            }),
        ]
        .spacing(2),
        Space::with_width(Length::Fill),
        button(icon_close(14.0))
            .style(ghost_button)
            .padding([6, 8])
            .on_press(on_close_modal.clone()),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    // 2. Sidebar Navigation Buttons
    let sidebar_btn = |cat: SettingsCategory, icon: Element<'a, Message>| {
        let is_selected = selected_category == cat;
        button(
            row![
                icon,
                text(cat.label()).size(13),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .style(settings_category_button(is_selected))
        .padding([9, 14])
        .width(Length::Fill)
        .on_press(on_select_category(cat))
    };

    let sidebar = column![
        sidebar_btn(SettingsCategory::Playback, icon_play(15.0)),
        sidebar_btn(SettingsCategory::Appearance, icon_theater(15.0)),
        sidebar_btn(SettingsCategory::System, icon_pip(15.0)),
        sidebar_btn(SettingsCategory::Storage, icon_trash(15.0)),
        sidebar_btn(SettingsCategory::Account, icon_user(15.0)),
        Space::with_height(Length::Fill),
    ]
    .spacing(4)
    .width(Length::Fixed(180.0));

    // Section Card Helper
    let section_card = |content: Column<'a, Message>| -> Element<'a, Message> {
        container(content)
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgb8(0x18, 0x18, 0x1b).into()),
                border: iced::border::rounded(12)
                    .color(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.08))
                    .width(1.0),
                ..container::Style::default()
            })
            .padding(14)
            .width(Length::Fill)
            .into()
    };

    // 3. Tab Contents
    let content: Element<'a, Message> = match selected_category {
        SettingsCategory::Playback => {
            let res_options = [
                PreferredResolution::Res8K,
                PreferredResolution::Res4K,
                PreferredResolution::Res1440p,
                PreferredResolution::Res1080p,
                PreferredResolution::Res720p,
            ];
            let mut res_row = row![].spacing(6).align_y(Alignment::Center);
            for r in res_options {
                let is_selected = r == current_res;
                let btn = button(text(r.label()).size(12))
                    .style(segmented_button(is_selected))
                    .padding([5, 10])
                    .on_press(on_select_res(r));
                res_row = res_row.push(btn);
            }

            let codec_options = [
                PreferredCodec::Av1,
                PreferredCodec::Vp9,
                PreferredCodec::H264,
            ];
            let mut codec_row = row![].spacing(6).align_y(Alignment::Center);
            for c in codec_options {
                let is_selected = c == current_codec;
                let btn = button(text(c.label()).size(12))
                    .style(segmented_button(is_selected))
                    .padding([5, 10])
                    .on_press(on_select_codec(c));
                codec_row = codec_row.push(btn);
            }

            let audio_options = [
                PreferredAudioLanguage::Original,
                PreferredAudioLanguage::Spanish,
                PreferredAudioLanguage::English,
            ];
            let mut audio_row = row![].spacing(6).align_y(Alignment::Center);
            for a in audio_options {
                let is_selected = a == current_audio_lang;
                let btn = button(text(a.label()).size(12))
                    .style(segmented_button(is_selected))
                    .padding([5, 10])
                    .on_press(on_select_audio_lang(a));
                audio_row = audio_row.push(btn);
            }

            let fallback_hint = text(
                "Fallback Inteligente: Si el video no dispone de la calidad o códec seleccionado, Mitub desciende en cascada (8K -> 4K -> 1440p -> 1080p -> 720p y AV1 -> VP9 -> H.264) asegurando máxima fidelidad sin interrupciones.",
            )
            .size(11)
            .color(COLOR_TEXT_SECONDARY);

            column![
                text("Preferencias de Reproducción").size(15).color(COLOR_TEXT_PRIMARY),
                section_card(
                    column![
                        column![
                            text("Resolución Máxima").size(12).color(COLOR_TEXT_SECONDARY),
                            res_row,
                        ].spacing(6),
                        column![
                            text("Códec Preferido").size(12).color(COLOR_TEXT_SECONDARY),
                            codec_row,
                        ].spacing(6),
                        column![
                            text("Pista de Audio Predeterminada").size(12).color(COLOR_TEXT_SECONDARY),
                            audio_row,
                        ].spacing(6),
                        fallback_hint,
                    ]
                    .spacing(12),
                ),
            ]
            .spacing(12)
            .into()
        }

        SettingsCategory::Appearance => {
            let theme_row = row![
                button(text("Oscuro (YouTube)").size(12))
                    .style(segmented_button(current_theme == crate::config::AppTheme::Dark))
                    .padding([5, 12])
                    .on_press(on_select_theme(crate::config::AppTheme::Dark)),
                button(text("Dark AMOLED (Negro Puro)").size(12))
                    .style(segmented_button(current_theme == crate::config::AppTheme::Amoled))
                    .padding([5, 12])
                    .on_press(on_select_theme(crate::config::AppTheme::Amoled)),
            ]
            .spacing(6);

            let style_row = row![
                button(text("Squircle (YouTube)").size(12))
                    .style(segmented_button(current_card_style == crate::config::CardStyle::Squircle))
                    .padding([5, 12])
                    .on_press(on_select_card_style(crate::config::CardStyle::Squircle)),
                button(text("Rectangular").size(12))
                    .style(segmented_button(current_card_style == crate::config::CardStyle::Rectangular))
                    .padding([5, 12])
                    .on_press(on_select_card_style(crate::config::CardStyle::Rectangular)),
            ]
            .spacing(6);

            let cols_row = row![
                button(text("4 (Original)").size(12))
                    .style(segmented_button(current_columns == crate::config::GridColumnsConfig::Cols4))
                    .padding([5, 10])
                    .on_press(on_select_home_columns(crate::config::GridColumnsConfig::Cols4)),
                button(text("Auto").size(12))
                    .style(segmented_button(current_columns == crate::config::GridColumnsConfig::Auto))
                    .padding([5, 10])
                    .on_press(on_select_home_columns(crate::config::GridColumnsConfig::Auto)),
                button(text("2").size(12))
                    .style(segmented_button(current_columns == crate::config::GridColumnsConfig::Cols2))
                    .padding([5, 10])
                    .on_press(on_select_home_columns(crate::config::GridColumnsConfig::Cols2)),
                button(text("5").size(12))
                    .style(segmented_button(current_columns == crate::config::GridColumnsConfig::Cols5))
                    .padding([5, 10])
                    .on_press(on_select_home_columns(crate::config::GridColumnsConfig::Cols5)),
                button(text("6").size(12))
                    .style(segmented_button(current_columns == crate::config::GridColumnsConfig::Cols6))
                    .padding([5, 10])
                    .on_press(on_select_home_columns(crate::config::GridColumnsConfig::Cols6)),
            ]
            .spacing(6);

            let row_custom_titlebar = row![
                column![
                    text("Integrar Pestañas en Barra de Título (Estilo Firefox / CSD)").size(13).color(COLOR_TEXT_PRIMARY),
                    text("Unifica las pestañas y los controles de ventana en el header sin barra nativa del sistema.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(custom_titlebar, on_toggle_custom_titlebar),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            let row_tab_two_rows = row![
                column![
                    text("Mostrar Pestañas en Dos Filas").size(13).color(COLOR_TEXT_PRIMARY),
                    text("Cuando las pestañas no caben en una fila, se reparten en dos filas para mantenerlas visibles sin desplazamiento horizontal.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(tab_two_rows, on_toggle_tab_two_rows),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            let row_subscriptions_sidebar = row![
                column![
                    text("Barra Lateral de Suscripciones").size(13).color(COLOR_TEXT_PRIMARY),
                    text("Muestra tus canales suscriptos a la izquierda del Home con indicador de videos nuevos y directos.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(show_subscriptions_sidebar, on_toggle_subscriptions_sidebar),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            column![
                text("Apariencia y Diseño").size(15).color(COLOR_TEXT_PRIMARY),
                section_card(
                    column![
                        row_custom_titlebar,
                        row_tab_two_rows,
                        row_subscriptions_sidebar,
                        column![
                            text("Tema de la Interfaz").size(12).color(COLOR_TEXT_SECONDARY),
                            theme_row,
                        ].spacing(6),
                        column![
                            text("Bordes de Miniaturas").size(12).color(COLOR_TEXT_SECONDARY),
                            style_row,
                        ].spacing(6),
                        column![
                            text("Columnas de la Cuadrícula del Home").size(12).color(COLOR_TEXT_SECONDARY),
                            cols_row,
                        ].spacing(6),
                        text("El modo AMOLED apaga totalmente los píxeles negros (#000000) para máxima eficiencia y contraste.")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                    ]
                    .spacing(12),
                ),
            ]
            .spacing(12)
            .into()
        }

        SettingsCategory::System => {
            let row_incognito = row![
                column![
                    text("Modo Incógnito (No dejar rastro)").size(13).color(COLOR_TEXT_PRIMARY),
                    text("No marca videos como vistos ni reporta tiempo a YouTube, y desactiva el historial local.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(incognito_mode, on_toggle_incognito),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            let row_auto_pip = row![
                column![
                    text("PiP Automático al cambiar de ventana (Alt+Tab)").size(13).color(COLOR_TEXT_PRIMARY),
                    text("Activa la ventana flotante automáticamente al cambiar a otra app y la restaura al volver.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(auto_pip_on_unfocus, on_toggle_auto_pip),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            let row_buffer_tabs = row![
                column![
                    text("Buffer y Precarga Completa en Pestañas").size(13).color(COLOR_TEXT_PRIMARY),
                    text("Descarga el video completo en segundo plano para saltar de pestaña y buscar con 0ms de espera.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(full_buffer_tabs, on_toggle_full_buffer_tabs),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            let row_tray = row![
                column![
                    text("Cerrar a la Bandeja del Sistema (Segundo plano)").size(13).color(COLOR_TEXT_PRIMARY),
                    text("Al pulsar la X de la ventana, mantiene la app y el audio sonando en la bandeja del sistema.")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Length::Fill),
                render_toggle_switch(close_to_tray, on_toggle_close_to_tray),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            column![
                text("Multitarea y Sistema").size(15).color(COLOR_TEXT_PRIMARY),
                section_card(
                    column![
                        row_incognito,
                        container(Space::with_height(Length::Fixed(1.0)))
                            .width(Length::Fill)
                            .style(|_t| container::Style {
                                background: Some(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.05).into()),
                                ..container::Style::default()
                            }),
                        row_auto_pip,
                        container(Space::with_height(Length::Fixed(1.0)))
                            .width(Length::Fill)
                            .style(|_t| container::Style {
                                background: Some(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.05).into()),
                                ..container::Style::default()
                            }),
                        row_buffer_tabs,
                        container(Space::with_height(Length::Fixed(1.0)))
                            .width(Length::Fill)
                            .style(|_t| container::Style {
                                background: Some(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.05).into()),
                                ..container::Style::default()
                            }),
                        row_tray,
                    ]
                    .spacing(10),
                ),
            ]
            .spacing(12)
            .into()
        }

        SettingsCategory::Storage => {
            let current_idx = limit_to_index(max_cache_size_bytes);
            let current_limit_label = CACHE_LIMIT_LABELS.get(current_idx).copied().unwrap_or("10 GB (Estándar)");

            let cache_slider = slider(
                0..=5_u8,
                current_idx as u8,
                move |val| on_change_cache_limit(val as usize),
            )
            .step(1_u8)
            .style(youtube_seek_slider)
            .width(Length::Fixed(240.0));

            let clear_cache_btn = button(
                row![
                    icon_trash(13.0),
                    text(format!("Limpiar caché ({})", format_size(current_cache_size_bytes))).size(12),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(secondary_button)
            .padding([6, 12])
            .on_press(on_clear_cache);

            let cache_slider_col = column![
                row![
                    text("Tope: ").size(12).color(COLOR_TEXT_SECONDARY),
                    text(current_limit_label).size(12).color(COLOR_ACCENT_RED),
                    Space::with_width(Length::Fixed(12.0)),
                    text(format!("Videos en disco: {} / {}", format_size(current_cache_size_bytes), if max_cache_size_bytes == u64::MAX { "sin límite".to_string() } else { format_size(max_cache_size_bytes) })).size(12).color(COLOR_TEXT_SECONDARY),
                ]
                .align_y(Alignment::Center),
                cache_slider,
                row![
                    text("1 GB").size(10).color(COLOR_TEXT_SECONDARY),
                    Space::with_width(Length::Fill),
                    text("2 GB").size(10).color(COLOR_TEXT_SECONDARY),
                    Space::with_width(Length::Fill),
                    text("5 GB").size(10).color(COLOR_TEXT_SECONDARY),
                    Space::with_width(Length::Fill),
                    text("10 GB").size(10).color(COLOR_ACCENT_RED),
                    Space::with_width(Length::Fill),
                    text("20 GB").size(10).color(COLOR_TEXT_SECONDARY),
                    Space::with_width(Length::Fill),
                    text("Ilimitado").size(10).color(COLOR_TEXT_SECONDARY),
                ]
                .width(Length::Fixed(240.0)),
            ]
            .spacing(4);

            let cache_controls_row = row![
                cache_slider_col,
                Space::with_width(Length::Fixed(16.0)),
                clear_cache_btn,
            ]
            .align_y(Alignment::Center);

            column![
                text("Almacenamiento y Caché").size(15).color(COLOR_TEXT_PRIMARY),
                section_card(
                    column![
                        text("Límite de Caché de Video").size(12).color(COLOR_TEXT_SECONDARY),
                        cache_controls_row,
                        text("Almacenamiento persistente en disco (~/.cache/mitub/video_cache). Al alcanzar el tope configurado, Mitub purga automáticamente los videos más antiguos (LRU).")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                    ]
                    .spacing(10),
                ),
            ]
            .spacing(12)
            .into()
        }

        SettingsCategory::Account => {
            let subs_nav_btn = button(
                row![
                    icon_subscriptions(15.0),
                    text("Suscripciones").size(12).color(COLOR_TEXT_PRIMARY),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(secondary_button)
            .padding([7, 12])
            .on_press(on_open_subscriptions);

            let history_nav_btn = button(
                row![
                    icon_history(15.0),
                    text("Historial").size(12).color(COLOR_TEXT_PRIMARY),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(secondary_button)
            .padding([7, 12])
            .on_press(on_open_history);

            let playlists_nav_btn = button(
                row![
                    icon_playlist(15.0),
                    text("Playlists").size(12).color(COLOR_TEXT_PRIMARY),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(secondary_button)
            .padding([7, 12])
            .on_press(on_open_playlists);

            let nav_card = section_card(
                column![
                    text("Tu Biblioteca de YouTube").size(13).color(COLOR_TEXT_PRIMARY),
                    row![subs_nav_btn, history_nav_btn, playlists_nav_btn]
                        .spacing(8)
                        .align_y(Alignment::Center),
                ]
                .spacing(8),
            );

            let chrome_failed = status_msg.starts_with("Error al importar Chrome")
                || status_msg.contains("No se detectó ninguna sesión")
                || status_msg.contains("App-Bound");

            let auth_action_content: Element<'a, Message> = if is_authenticated {
                let logout_btn = button(
                    row![
                        icon_logout(13.0),
                        text("Cerrar Sesión").size(12).color(COLOR_TEXT_PRIMARY),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(secondary_button)
                .padding([6, 14])
                .on_press(on_logout);

                let sync_btn = button(
                    row![
                        icon_user(13.0),
                        text("Re-sincronizar").size(12).color(COLOR_TEXT_PRIMARY),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(ghost_button)
                .padding([6, 12])
                .on_press(on_sync_browser_session.clone());

                row![
                    text("Sesión sincronizada activamente.")
                        .size(12)
                        .color(COLOR_TEXT_SECONDARY),
                    Space::with_width(Length::Fill),
                    sync_btn,
                    logout_btn,
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
            } else {
                let browser_login_btn = button(
                    row![
                        icon_user_dark(14.0),
                        text("1. Abrir inicio de sesión en Navegador").size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(primary_button)
                .padding([8, 14])
                .on_press(on_open_browser_login);

                let sync_browser_btn = button(
                    row![
                        icon_play(12.0),
                        text("2. Sincronizar sesión activa").size(12).color(COLOR_TEXT_PRIMARY),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(secondary_button)
                .padding([8, 14])
                .on_press(on_sync_browser_session);

                let firefox_btn = button(
                    column![
                        text("Firefox").size(12).color(COLOR_TEXT_PRIMARY),
                        text("Importación automática").size(10).color(COLOR_TEXT_SECONDARY),
                    ]
                    .spacing(2),
                )
                .style(secondary_button)
                .padding([8, 12])
                .width(Length::Fill)
                .on_press(on_import_firefox);

                let chrome_btn = button(
                    column![
                        text("Chrome / Chromium").size(12).color(COLOR_TEXT_PRIMARY),
                        text("Importación automática").size(10).color(COLOR_TEXT_SECONDARY),
                    ]
                    .spacing(2),
                )
                .style(secondary_button)
                .padding([8, 12])
                .width(Length::Fill)
                .on_press(on_import_chrome);

                let chrome_help_card: Element<'a, Message> = container(
                    column![
                        row![
                            icon_settings(13.0),
                            text("¿Chrome no importó tu sesión?")
                                .size(12)
                                .color(COLOR_TEXT_PRIMARY),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        text("Sigue estos pasos, en orden:")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                        text("1. Abre Chrome y confirma en youtube.com que ya estás con tu cuenta.")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                        text("2. Cierra Chrome por completo (en Windows: icono de la bandeja → Salir).")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                        text("3. Vuelve aquí y pulsa otra vez “Importar desde Chrome”.")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                        text("4. Si sigue fallando en Windows, Chrome 127+ usa cifrado App-Bound (v20). Usa Firefox: es la opción más fiable.")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                        text("5. Plan B: instala la extensión “Get cookies.txt LOCALLY”, exporta youtube.com y pega aquí la línea de SAPISID o el header Cookie completo.")
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                        text("En Linux, además, necesitas yt-dlp instalado y el llavero de GNOME/KWallet desbloqueado.")
                            .size(10)
                            .color(COLOR_TEXT_SECONDARY),
                    ]
                    .spacing(6),
                )
                .style(|_t| container::Style {
                    background: Some(iced::Color::from_rgba(0.16, 0.13, 0.07, 0.95).into()),
                    border: iced::border::rounded(10)
                        .color(iced::Color::from_rgb8(0x8a, 0x6d, 0x2f))
                        .width(1.0),
                    ..container::Style::default()
                })
                .padding(12)
                .width(Length::Fill)
                .into();

                let input = text_input("O pega aquí tu Cookie: SAPISID=...; HSID=...", raw_cookie_input)
                    .on_input(on_cookie_input)
                    .style(search_input)
                    .padding(8);

                let save_btn = button(text("Guardar Cookies").size(12))
                    .style(primary_button)
                    .padding([6, 12])
                    .on_press(on_save_raw_cookie);

                let mut import_section = column![
                    text("Importar directamente desde un navegador")
                        .size(11)
                        .color(COLOR_TEXT_SECONDARY),
                    row![firefox_btn, chrome_btn]
                        .spacing(8)
                        .align_y(Alignment::Center),
                ]
                .spacing(6);

                if chrome_failed {
                    import_section = import_section.push(chrome_help_card);
                }

                column![
                    text(
                        "Inicia sesión para sincronizar tus suscripciones, historial y recomendaciones.\nTus credenciales se conservan localmente y nunca salen de tu equipo.",
                    )
                    .size(11)
                    .color(COLOR_TEXT_SECONDARY),
                    row![browser_login_btn, sync_browser_btn].spacing(8).align_y(Alignment::Center),
                    import_section,
                    input,
                    row![save_btn].align_y(Alignment::Center),
                ]
                .spacing(8)
                .into()
            };

            let auth_card = section_card(
                column![
                    text("Gestión de Cuenta").size(13).color(COLOR_TEXT_PRIMARY),
                    auth_action_content,
                ]
                .spacing(8),
            );

            column![
                text("Cuenta y Biblioteca").size(15).color(COLOR_TEXT_PRIMARY),
                nav_card,
                auth_card,
                text(status_msg).size(11).color(COLOR_TEXT_SECONDARY),
            ]
            .spacing(12)
            .into()
        }
    };

    let content_scroll = scrollable(
        container(content)
            .padding(iced::Padding { top: 0.0, right: 8.0, bottom: 0.0, left: 0.0 })
            .width(Length::Fill)
    )
    .height(Length::Fill);

    let modal_body = row![
        sidebar,
        container(Space::with_width(Length::Fixed(1.0)))
            .height(Length::Fill)
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.08).into()),
                ..container::Style::default()
            }),
        container(content_scroll)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .spacing(14)
    .height(Length::Fill);

    let modal_content = column![
        profile_header,
        container(Space::with_height(Length::Fixed(1.0)))
            .width(Length::Fill)
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.08).into()),
                ..container::Style::default()
            }),
        modal_body,
    ]
    .spacing(12)
    .height(Length::Fill);

    let t = anim_progress.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t).powi(3);

    let target_w = 760.0_f32.min((win_w - 32.0).max(320.0));
    let target_h = 520.0_f32.min((win_h - 80.0).max(260.0));
    let cur_w = 220.0 + (target_w - 220.0) * ease;
    let cur_h = 120.0 + (target_h - 120.0) * ease;

    // Emerge from the top-right Settings button (near right=16, top=header_h+6)
    // and smoothly expand to the centered position.
    let start_top = header_h + 6.0;
    let start_right = 16.0_f32;
    let end_top = ((win_h - target_h) * 0.5).max(start_top);
    let end_right = ((win_w - target_w) * 0.5).max(16.0);
    let cur_top = start_top + (end_top - start_top) * ease;
    let cur_right = start_right + (end_right - start_right) * ease;

    let modal_box = container(modal_content)
        .style(card_container)
        .padding(20)
        .width(Length::Fixed(cur_w))
        .height(Length::Fixed(cur_h))
        .clip(true);

    let clickable_modal = mouse_area(modal_box).on_press(on_modal_click_trap);

    let backdrop_alpha = 0.7 * ease;
    let backdrop = mouse_area(
        container(clickable_modal)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Top)
            .padding(iced::Padding {
                top: cur_top,
                right: cur_right,
                bottom: 0.0,
                left: 0.0,
            })
            .style(move |_t| container::Style {
                background: Some(iced::Color::from_rgba(0.0, 0.0, 0.0, backdrop_alpha).into()),
                ..container::Style::default()
            })
    )
    .on_press(on_close_modal);

    backdrop.into()
}



/// A video entry shown in the Downloads view (in-flight or stored in the local cache).
pub struct DownloadItem {
    pub video_id: String,
    pub title: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub is_complete: bool,
    pub cached_at: i64,
}

pub fn view_downloads<'a, Message: Clone + 'static>(
    mut items: Vec<DownloadItem>,
    auto_delete: AutoDeletePeriod,
    on_auto_delete: impl Fn(AutoDeletePeriod) -> Message + Copy + 'static,
    on_open: impl Fn(String) -> Message + Copy + 'static,
    on_delete: impl Fn(String) -> Message + Copy + 'static,
) -> Element<'a, Message> {
    // Newest first so the history groups appear in chronological order.
    items.sort_by(|a, b| b.cached_at.cmp(&a.cached_at));

    let total_items = items.len();
    let completed = items.iter().filter(|item| item.is_complete).count();
    let used: u64 = items.iter().map(|item| item.downloaded_bytes).sum();

    use chrono::Datelike;
    let now = chrono::Local::now();
    let today = now.date_naive();
    let week_start = today
        - chrono::Duration::days(today.weekday().num_days_from_monday() as i64);

    let mut groups: Vec<(String, Vec<DownloadItem>)> = Vec::new();
    for item in items {
        let label = download_group_label(item.cached_at, today, week_start);
        if let Some((_, bucket)) = groups.iter_mut().find(|(name, _)| name == &label) {
            bucket.push(item);
        } else {
            groups.push((label, vec![item]));
        }
    }

    let mut list = Column::new().spacing(10).padding([8, 0]);
    list = list.push(text("Descargas").size(22).color(COLOR_TEXT_PRIMARY));

    if groups.is_empty() {
        list = list.push(
            text("No hay videos descargados ni bufferizados localmente.")
                .size(13)
                .color(COLOR_TEXT_SECONDARY),
        );
    }

    for (label, bucket) in groups {
        list = list.push(
            row![
                container(Space::new(Length::Fixed(3.0), Length::Fixed(16.0)))
                    .style(|_t| container::Style {
                        background: Some(iced::Color::from_rgb8(0x3e, 0xa6, 0xff).into()),
                        border: iced::border::rounded(2),
                        ..container::Style::default()
                    }),
                text(label).size(13).color(COLOR_TEXT_PRIMARY),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        );

        for item in bucket {
            let speed_str = crate::cache_manager::format_speed(item.speed_bytes_per_sec);
            let status_row: Element<'a, Message> = if item.is_complete {
                row![
                    icon_check_circle(12.0),
                    text(format!("Descargado · {}", format_size(item.downloaded_bytes)))
                        .size(12)
                        .color(iced::Color::from_rgb8(0x2b, 0xa6, 0x40)),
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            } else {
                let status_text = if item.total_bytes > 0 {
                    if !speed_str.is_empty() {
                        format!(
                            "Descargando {}% · {} / {} · {}",
                            item.percent,
                            format_size(item.downloaded_bytes),
                            format_size(item.total_bytes),
                            speed_str
                        )
                    } else {
                        format!(
                            "Descargando {}% · {} / {}",
                            item.percent,
                            format_size(item.downloaded_bytes),
                            format_size(item.total_bytes)
                        )
                    }
                } else if !speed_str.is_empty() {
                    format!("Descargando {}% · {}", item.percent, speed_str)
                } else {
                    format!("Descargando {}%", item.percent)
                };
                text(status_text).size(12).color(COLOR_TEXT_SECONDARY).into()
            };
            let bar_color = if item.is_complete {
                iced::Color::from_rgb8(0x2b, 0xa6, 0x40)
            } else {
                iced::Color::from_rgb8(0x3e, 0xa6, 0xff)
            };
            let content = column![
                text(item.title).size(14).color(COLOR_TEXT_PRIMARY),
                iced::widget::progress_bar(0.0..=100.0, item.percent as f32)
                    .height(6)
                    .style(move |_t: &Theme| iced::widget::progress_bar::Style {
                        background: COLOR_SURFACE_HOVER.into(),
                        bar: bar_color.into(),
                        border: iced::border::rounded(3),
                    }),
                status_row,
            ]
            .spacing(6);

            let open_btn = button(content)
                .style(secondary_button)
                .padding([10, 14])
                .width(Length::Fill)
                .on_press(on_open(item.video_id.clone()));

            let delete_btn = button(
                row![
                    icon_trash(14.0),
                    text("Eliminar").size(12).color(iced::Color::from_rgb8(0xff, 0x66, 0x66)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(move |_theme, status| {
                let bg = match status {
                    button::Status::Hovered => iced::Color::from_rgb8(0x5a, 0x1a, 0x1a),
                    button::Status::Pressed => iced::Color::from_rgb8(0x7a, 0x20, 0x20),
                    _ => COLOR_SURFACE,
                };
                let border_col = if status == button::Status::Hovered {
                    iced::Color::from_rgb8(0xff, 0x44, 0x44)
                } else {
                    COLOR_BORDER
                };
                button::Style {
                    background: Some(bg.into()),
                    border: iced::border::rounded(10).color(border_col).width(1.0),
                    ..button::Style::default()
                }
            })
            .padding([10, 14])
            .on_press(on_delete(item.video_id));

            list = list.push(
                row![open_btn, delete_btn]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            );
        }
    }

    let storage = crate::cache_manager::storage_info();
    let stat = |label: &'static str, value: String| -> Element<'a, Message> {
        row![
            text(label).size(12).color(COLOR_TEXT_SECONDARY),
            Space::with_width(Length::Fill),
            text(value).size(12).color(COLOR_TEXT_PRIMARY),
        ]
        .align_y(Alignment::Center)
        .into()
    };
    let mut periods = row![].spacing(4);
    for period in AutoDeletePeriod::ALL {
        let selected = period == auto_delete;
        let period_label = period.label();
        periods = periods.push(
            button(text(period_label).size(10.5).color(if selected {
                iced::Color::from_rgb8(0x0f, 0x0f, 0x12)
            } else {
                COLOR_TEXT_PRIMARY
            }))
            .style(move |_theme, status| {
                let bg = if selected {
                    iced::Color::from_rgb8(0x8b, 0x5c, 0xf6)
                } else if status == button::Status::Hovered {
                    COLOR_SURFACE_HOVER
                } else {
                    COLOR_SURFACE
                };
                button::Style {
                    background: Some(bg.into()),
                    border: iced::border::rounded(8).color(COLOR_BORDER).width(1.0),
                    ..button::Style::default()
                }
            })
            .padding([5, 7])
            .on_press(on_auto_delete(period)),
        );
    }

    let disk_fraction = if storage.total > 0 {
        (used as f32 / storage.total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let storage_panel: Element<'a, Message> = container(
        column![
            text("Almacenamiento").size(16).color(COLOR_TEXT_PRIMARY),
            stat("Videos", completed.to_string()),
            stat("En curso", (total_items - completed).to_string()),
            stat("Ocupado por descargas", format_size(used)),
            stat(
                "Usado en disco",
                format_size(storage.total.saturating_sub(storage.free)),
            ),
            stat("Espacio disponible", format_size(storage.available)),
            iced::widget::progress_bar(0.0..=100.0, disk_fraction * 100.0)
                .height(7)
                .style(|_t: &Theme| iced::widget::progress_bar::Style {
                    background: COLOR_SURFACE_HOVER.into(),
                    bar: iced::Color::from_rgb8(0x3e, 0xa6, 0xff).into(),
                    border: iced::border::rounded(4),
                }),
            stat("Disco total", format_size(storage.total)),
            container(Space::new(Length::Fill, Length::Fixed(1.0)))
                .style(|_t| container::Style {
                    background: Some(COLOR_BORDER.into()),
                    ..container::Style::default()
                }),
            text("Auto-eliminar descargas").size(12).color(COLOR_TEXT_PRIMARY),
            text("Borra archivos más viejos que:").size(10.5).color(COLOR_TEXT_SECONDARY),
            periods,
        ]
        .spacing(10),
    )
    .padding(16)
    .width(Length::Fixed(320.0))
    .style(|_t| container::Style {
        background: Some(COLOR_SURFACE.into()),
        border: iced::border::rounded(12).color(COLOR_BORDER).width(1.0),
        ..container::Style::default()
    })
    .into();

    row![
        scrollable(list).width(Length::Fill).height(Length::Fill),
        storage_panel
    ]
    .spacing(16)
    .padding(16)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn download_group_label(ts: i64, today: chrono::NaiveDate, week_start: chrono::NaiveDate) -> String {
    use chrono::{Datelike, TimeZone};
    if ts <= 0 {
        return "Anteriores".to_string();
    }
    let Some(date) = chrono::Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.date_naive())
    else {
        return "Anteriores".to_string();
    };
    if date >= today {
        "Hoy".to_string()
    } else if date == today - chrono::Duration::days(1) {
        "Ayer".to_string()
    } else if date >= week_start {
        "Esta semana".to_string()
    } else if date.year() == today.year() && date.month() == today.month() {
        "Este mes".to_string()
    } else {
        format!("{} {}", download_month_name(date.month()), date.year())
    }
}

fn download_month_name(month: u32) -> &'static str {
    match month {
        1 => "Enero",
        2 => "Febrero",
        3 => "Marzo",
        4 => "Abril",
        5 => "Mayo",
        6 => "Junio",
        7 => "Julio",
        8 => "Agosto",
        9 => "Septiembre",
        10 => "Octubre",
        11 => "Noviembre",
        _ => "Diciembre",
    }
}

/// Google-style account dropdown anchored under the profile button.
pub fn view_account_dropdown<'a, Message: Clone + 'static>(
    accounts: &'a [crate::accounts::AccountEntry],
    active_id: &'a str,
    active_authenticated: bool,
    logged_in_ids: &'a std::collections::HashSet<String>,
    avatar_handles: &'a std::collections::HashMap<String, iced::widget::image::Handle>,
    anchor_right: f32,
    top: f32,
    on_select: impl Fn(String) -> Message + Copy + 'static,
    on_delete: impl Fn(String) -> Message + Copy + 'static,
    on_login: Message,
    on_add: Message,
    on_logout: Message,
    on_settings: Message,
    on_close: Message,
) -> Element<'a, Message> {
    const CARD_W: f32 = 310.0;
    const GAP: f32 = 10.0;

    // Transparent click-catcher: clicking anywhere else closes the dropdown.
    let scrim = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(on_close.clone());

    let avatar_for = |account: &crate::accounts::AccountEntry| -> Element<'a, Message> {
        let handle = account
            .avatar_url
            .as_ref()
            .and_then(|url| avatar_handles.get(url));
        if let Some(handle) = handle {
            container(
                image(handle.clone())
                    .width(Length::Fixed(36.0))
                    .height(Length::Fixed(36.0))
                    .content_fit(iced::ContentFit::Cover),
            )
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(36.0))
            .style(|_t| container::Style {
                border: iced::border::rounded(18).color(COLOR_BORDER).width(1.0),
                ..container::Style::default()
            })
            .into()
        } else {
            let initial = account
                .name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            container(text(initial).size(15).color(iced::Color::WHITE))
                .width(Length::Fixed(36.0))
                .height(Length::Fixed(36.0))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center)
                .style(|_t| container::Style {
                    background: Some(iced::Color::from_rgb8(0x8b, 0x5c, 0xf6).into()),
                    border: iced::border::rounded(18),
                    ..container::Style::default()
                })
                .into()
        }
    };

    let menu_row_style = |_t: &Theme, status: button::Status| button::Style {
        background: Some(
            match status {
                button::Status::Hovered => COLOR_SURFACE_HOVER,
                _ => iced::Color::TRANSPARENT,
            }
            .into(),
        ),
        border: iced::border::rounded(8),
        ..button::Style::default()
    };

    let mut rows = Column::new().spacing(2);
    for account in accounts {
        let is_active = account.id == active_id;
        let has_session = logged_in_ids.contains(&account.id);
        let subtitle = if is_active && active_authenticated {
            "Cuenta activa"
        } else if has_session {
            "Cambiar a esta cuenta"
        } else {
            "Sesión cerrada · click para iniciar sesión"
        };
        let row = row![
            avatar_for(account),
            column![
                text(account.name.clone()).size(13).color(COLOR_TEXT_PRIMARY),
                text(subtitle).size(10.5).color(COLOR_TEXT_SECONDARY),
            ]
            .spacing(1),
            Space::with_width(Length::Fill),
            if is_active && active_authenticated {
                icon_check(15.0)
            } else {
                Space::with_width(Length::Fixed(0.0)).into()
            },
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let select_btn = button(row)
            .width(Length::Fill)
            .padding([6, 8])
            .style(menu_row_style)
            .on_press(on_select(account.id.clone()));

        let delete_btn = button(icon_close(12.0))
            .padding([6, 7])
            .style(ghost_button)
            .on_press(on_delete(account.id.clone()));

        rows = rows.push(
            row![select_btn, delete_btn]
                .spacing(2)
                .align_y(Alignment::Center),
        );
    }

    let divider = || {
        container(Space::new(Length::Fill, Length::Fixed(1.0))).style(|_t| container::Style {
            background: Some(COLOR_BORDER.into()),
            ..container::Style::default()
        })
    };

    let action_row = |icon: Element<'a, Message>, label: &'a str, danger: bool| {
        row![
            icon,
            text(label).size(12.5).color(if danger {
                iced::Color::from_rgb8(0xff, 0x77, 0x77)
            } else {
                COLOR_TEXT_PRIMARY
            }),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    };

    let mut menu = Column::new().spacing(2);
    if !active_authenticated {
        menu = menu.push(
            button(
                row![
                    icon_user(14.0),
                    text("Iniciar sesión en esta cuenta").size(12.5).color(iced::Color::WHITE),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 8])
            .style(|_t, status| button::Style {
                background: Some(
                    if status == button::Status::Hovered {
                        iced::Color::from_rgb8(0x7a, 0x4d, 0xe0)
                    } else {
                        iced::Color::from_rgb8(0x8b, 0x5c, 0xf6)
                    }
                    .into(),
                ),
                border: iced::border::rounded(8),
                text_color: iced::Color::WHITE,
                ..button::Style::default()
            })
            .on_press(on_login),
        );
    }
    menu = menu.push(rows);
    menu = menu.push(divider());
    menu = menu.push(
        button(action_row(icon_user(14.0), "Agregar cuenta", false))
            .width(Length::Fill)
            .padding([7, 8])
            .style(menu_row_style)
            .on_press(on_add),
    );
    menu = menu.push(
        button(action_row(icon_settings(14.0), "Ajustes", false))
            .width(Length::Fill)
            .padding([7, 8])
            .style(menu_row_style)
            .on_press(on_settings),
    );
    if active_authenticated {
        menu = menu.push(divider());
        menu = menu.push(
            button(action_row(icon_logout(14.0), "Cerrar sesión de esta cuenta", true))
                .width(Length::Fill)
                .padding([7, 8])
                .style(menu_row_style)
                .on_press(on_logout),
        );
    }

    let card = container(menu)
        .width(Length::Fixed(CARD_W))
        .padding(6)
        .style(|_t| container::Style {
            background: Some(COLOR_BG.into()),
            border: iced::border::rounded(12).color(COLOR_BORDER).width(1.0),
            shadow: iced::Shadow {
                color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: iced::Vector::new(0.0, 6.0),
                blur_radius: 22.0,
            },
            ..container::Style::default()
        });

    let x = (anchor_right - CARD_W).max(GAP);

    let positioned = container(
        column![
            Space::with_height(Length::Fixed(top)),
            row![
                Space::with_width(Length::Fixed(x)),
                card,
                Space::with_width(Length::Fill),
            ],
        ]
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill);

    stack![scrim, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Confirmation dialog for logging out of an account and deleting its data.
pub fn view_delete_account_confirm<'a, Message: Clone + 'static>(
    account_name: &'a str,
    on_confirm: Message,
    on_cancel: Message,
) -> Element<'a, Message> {
    let scrim = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgba(0.0, 0.0, 0.0, 0.7).into()),
                ..container::Style::default()
            }),
    )
    .on_press(on_cancel.clone());

    let card = container(
        column![
            text(format!("¿Cerrar sesión de \"{account_name}\"?"))
                .size(16)
                .color(COLOR_TEXT_PRIMARY),
            text("Se eliminarán las pestañas, el historial y la sesión guardada de esta cuenta. Esta acción no se puede deshacer.")
                .size(11.5)
                .color(COLOR_TEXT_SECONDARY),
            text("Las descargas compartidas no se eliminan.")
                .size(10.5)
                .color(COLOR_TEXT_SECONDARY),
            row![
                Space::with_width(Length::Fill),
                button(text("Cancelar").size(12).color(COLOR_TEXT_PRIMARY))
                    .padding([7, 14])
                    .style(secondary_button)
                    .on_press(on_cancel),
                button(
                    text("Cerrar sesión y borrar")
                        .size(12)
                        .color(iced::Color::WHITE),
                )
                .padding([7, 14])
                .style(|_t, status| button::Style {
                    background: Some(
                        if status == button::Status::Hovered {
                            iced::Color::from_rgb8(0xd4, 0x3f, 0x3f)
                        } else {
                            iced::Color::from_rgb8(0xb9, 0x2f, 0x2f)
                        }
                        .into(),
                    ),
                    border: iced::border::rounded(8),
                    text_color: iced::Color::WHITE,
                    ..button::Style::default()
                })
                .on_press(on_confirm),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(420.0))
    .padding(20)
    .style(|_t| container::Style {
        background: Some(COLOR_BG.into()),
        border: iced::border::rounded(14).color(COLOR_BORDER).width(1.0),
        ..container::Style::default()
    });

    let centered = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center);

    stack![scrim, centered]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    enum TestMsg {
        NoOp,
        Tab(usize),
        Hover(usize, bool),
        Search(String),
        Scroll(iced::widget::scrollable::Viewport),
    }

    #[test]
    fn test_view_header_bar_multiple_tabs() {
        let tabs = vec![
            VideoTab {
                video_id: "v1".into(),
                title: "Rust Async Tutorial".into(),
                channel_name: "RustLang".into(),
                saved_pos_ms: 0,
                thumbnail_url: "".into(),
            },
            VideoTab {
                video_id: "v2".into(),
                title: "KDE Plasma 6 Overview".into(),
                channel_name: "KDE".into(),
                saved_pos_ms: 1000,
                thumbnail_url: "".into(),
            },
            VideoTab {
                video_id: "v3".into(),
                title: "Wayland Protocols Explained".into(),
                channel_name: "Linux".into(),
                saved_pos_ms: 5000,
                thumbnail_url: "".into(),
            },
        ];

        let _element = view_header_bar(
            "",
            200.0,
            false,
            0.0,
            false,
            &[],
            false,
            PowerProfile::Ac,
            false,
            None,
            None,
            0.0,
            false,
            false,
            false,
            false,
            &tabs,
            Some(0),
            None,
            None,
            None,
            false,
            None,
            None,
            1280.0,
            0.0,
            0.0,
            0.0,
            false,
            0.0,
            true,
            false,
            TestMsg::Search,
            TestMsg::NoOp,
            |_| TestMsg::NoOp,
            |_| TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            |_| TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::Tab,
            TestMsg::Tab,
            TestMsg::Tab,
            TestMsg::Hover,
            TestMsg::Scroll,
            TestMsg::Scroll,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
            TestMsg::NoOp,
        );
    }

    #[test]
    fn backdrops_build_for_fitted_and_clipped_holes() {
        let _main: Element<'_, TestMsg> = player_backdrop((24.0, -40.0, 960.0, 540.0));
        let _pip: Element<'_, TestMsg> = pip_backdrop((0.0, 20.0, 640.0, 360.0));
        let _zero: Element<'_, TestMsg> = pip_backdrop((0.0, 0.0, 0.0, 0.0));
    }
}

fn opaque_backdrop<'a, Message: 'static>(
    hole: (f32, f32, f32, f32),
    bg: Color,
) -> Element<'a, Message> {
    let (x, y, w, h) = hole;
    // Clip the hole horizontally and vertically so a partially scrolled or
    // offscreen player rect never leaves a transparent band at the window edge.
    let left = x.max(0.0);
    let right = (x + w).max(0.0);
    let w = (right - left).max(0.0);
    let x = left;
    let top = y.max(0.0);
    let bottom = (y + h).max(0.0);
    let h = (bottom - top).max(0.0);
    let y = top;
    let opaque = move |_t: &iced::Theme| container::Style {
        background: Some(bg.into()),
        ..container::Style::default()
    };
    let bar = |width: Length, height: Length| -> Element<'a, Message> {
        container(Space::new(width, height)).style(opaque).into()
    };
    column![
        bar(Length::Fill, Length::Fixed(y)),
        row![
            bar(Length::Fixed(x), Length::Fixed(h)),
            Space::new(Length::Fixed(w), Length::Fixed(h)),
            bar(Length::Fill, Length::Fixed(h)),
        ]
        .width(Length::Fill)
        .height(Length::Fixed(h)),
        bar(Length::Fill, Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Opaque backdrop that covers the whole window except the rectangular hole
/// where the native Wayland video plane is presented. Built from plain
/// containers (no canvas) so the compositor always receives fully opaque
/// pixels around the video.
pub fn player_backdrop<'a, Message: 'static>(
    hole: (f32, f32, f32, f32),
) -> Element<'a, Message> {
    opaque_backdrop(hole, color_bg())
}

/// Opaque black backdrop for the PiP window around the aspect-fitted native
/// video plane hole.
pub fn pip_backdrop<'a, Message: 'static>(
    hole: (f32, f32, f32, f32),
) -> Element<'a, Message> {
    opaque_backdrop(hole, Color::BLACK)
}
