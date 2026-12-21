#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod auth;
mod cache_manager;
mod config;
mod innertube;
mod live_chat;
mod player;
mod progressive_server;
mod wayland_plane;
mod power_manager;
mod ui;
mod diagnostics;
mod tray;

use auth::AuthSession;
use config::{AppConfig, AppTheme, PreferredCodec, PreferredResolution};
use innertube::{ChannelDetails, InnerTubeClient, VideoCard, WatchDetails};
use live_chat::{ChatMessage, LiveChatManager};
use player::WaylandZeroCopyPlayer;
use power_manager::{PowerManager, PowerProfile};
use ui::channel_view::view_channel_page;
use ui::home_view::{
    view_home_grid, view_subscriptions_sidebar, HoverPreviewView, SUBSCRIPTIONS_SIDEBAR_WIDTH,
};
use ui::icons::{icon_check_circle, icon_play};
use ui::osd_controls::OsdState;
use ui::theme::*;
use ui::watch_view::view_watch_page;
use ui::{view_auth_modal, view_header_bar, view_suggestions_overlay};

use iced::keyboard::key::Named;
use iced::keyboard::Key;
use iced::widget::{column, container, image, row, stack, text, Space};
use iced::window::{self, Id, Mode, Settings};
use iced::{Alignment, Element, Length, Size, Subscription, Task};
use raw_window_handle::RawWindowHandle;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

// Global Allocator with aggressive memory trimming
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// How long a loaded Subscriptions/History feed stays fresh before a silent refresh.
const FEED_CACHE_TTL: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewMode {
    Home,
    Subscriptions,
    History,
    Downloads,
    Playlists,
    Watch(String),
    Channel(String),
    VideoFullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipResizeEdge {
    Right,
    Bottom,
    BottomRight,
    Left,
    Top,
    TopLeft,
    TopRight,
    BottomLeft,
}

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    VideoFrameReady,
    PowerChanged(PowerProfile),
    WindowHandleAcquired(usize, usize),
    PipHandleAcquired(usize, usize),
    ClosePip,
    RestoreFromPip,
    OpenVideo(String),
    WatchDetailsLoaded(u64, Result<Arc<WatchDetails>, String>),
    OpenChannel(String),
    ChannelLoaded(Result<ChannelDetails, String>),
    SelectChannelTab(usize),
    GoHome,
    GoBack,
    OpenSubscriptions,
    SubscriptionsLoaded(Result<Vec<VideoCard>, String>),
    OpenHistory,
    OpenDownloads,
    DownloadsScanned(Vec<(String, String, u64, i64)>),
    SearchHoverChanged(bool),
    ProfileHoverChanged(bool),
    HistoryLoaded(Result<Vec<VideoCard>, String>),
    OpenPlaylists,
    PlaylistsLoaded(Result<Vec<VideoCard>, String>),
    UserProfileLoaded(Option<String>, Option<String>),
    AuthValidated(bool),
    UserAvatarDownloaded(image::Handle),
    AddToQueue(VideoCard),
    RemoveFromQueue(usize),
    ClearQueue,
    ToggleAutoplay,
    SearchInputChanged(String),
    SearchSubmitted,
    SuggestionsLoaded(u64, Vec<String>),
    SearchResultsLoaded(Result<Vec<VideoCard>, String>),
    SelectSuggestion(String),
    VideoHitboxClicked,
    PlayPauseToggle,
    StopPlayback,
    Seek(u64),
    SeekRelative(i64),
    WindowMinimizedStatus(bool),
    VolumeChanged(f32),
    ToggleMute,
    ToggleQualityMenu,
    SelectQuality(u32),
    ToggleSaveDefaultQuality,
    CloseOsdMenus,
    StartPipDrag,
    StartPipEdgeResize(PipResizeEdge),
    ToggleAudioMenu,
    SelectAudioTrack(usize),
    ToggleSpeedMenu,
    ChangePlaybackRate(f64),
    ToggleCaptions,
    SelectCaptionTrack(Option<usize>),
    CaptionsLoaded(String, Result<Vec<innertube::SubtitleCue>, String>),
    CommentsLoaded(u64, String, Result<Vec<innertube::CommentItem>, String>),
    RydCountsLoaded(String, String, String),
    ToggleTheater,
    ToggleFullscreen,
    TogglePip,
    OpenUrl(String),
    IpcUrlReceived(String),
    CopyToClipboard(String),
    CopyShareUrl,
    CopyDescription,
    CopyComment(usize),
    ToggleDescription,
    DescriptionAction(iced::widget::text_editor::Action),
    CommentAction(usize, iced::widget::text_editor::Action),
    RetryPlayback,
    ToggleChat,
    ToggleSubscribe,
    SubscribedResult(Result<bool, String>),
    LikeVideo,
    DislikeVideo,
    LikeStatusResult(Result<String, String>),
    OpenVideoInNewTab(String),
    SelectTab(usize),
    TabPressed(usize),
    CloseTab(usize),
    TabHoverChanged(usize, bool),
    RestoreClosedTab,
    ScrollTabsLeft,
    ScrollTabsRight,
    OpenEmptyTab,
    ToggleLoginModal,
    ToggleAccountSwitcher,
    SwitchAccount(String),
    AddAccount,
    LogoutAccount,
    SelectSettingsCategory(ui::SettingsCategory),
    CookieInputChanged(String),
    SaveRawCookie,
    OpenBrowserLogin,
    SyncBrowserSession,
    ImportFirefoxCookies,
    FirefoxCookiesImported(Result<AuthSession, String>),
    ImportChromeCookies,
    ChromeCookiesImported(Result<AuthSession, String>),
    Logout,
    SessionExpired,
    SetPreferredResolution(PreferredResolution),
    SetPreferredCodec(PreferredCodec),
    SetPreferredAudioLanguage(crate::config::PreferredAudioLanguage),
    SetCardStyle(crate::config::CardStyle),
    SetHomeColumns(crate::config::GridColumnsConfig),
    ToggleAutoPipOnUnfocus,
    ScalePip(f32),
    WatchDetailsLoadedPassive(Result<Arc<innertube::WatchDetails>, String>),
    ReloadFeed,
    HomeFeedLoaded(Result<Vec<VideoCard>, String>),
    ChatMessagesBatch(Vec<ChatMessage>),
    ThumbnailDownloaded(String, image::Handle, Option<image::Handle>, Option<iced::Color>),
    BlurredPosterReady(String, image::Handle),
    ThumbnailFailed(String),
    WatchScrolled(iced::widget::scrollable::Viewport),
    HomeScrolled(iced::widget::scrollable::Viewport),
    MoreFeedLoaded(Result<Vec<VideoCard>, String>),
    TabsScrolled(iced::widget::scrollable::Viewport),
    TabsFirstRowScrolled(iced::widget::scrollable::Viewport),
    TriggerFullBuffer(String),
    ProgressiveReady(String, String, Option<String>),
    FullBufferTitle(String, String),
    DeleteDownloadedVideo(String),
    VideoDeleted(u64, u64),
    FullBufferProgress(String, u8, u64, u64, u64),
    FullBufferComplete(String, PathBuf, Option<PathBuf>),
    FullBufferError(String, String),
    ToggleFullBufferTabs,
    SetCacheLimitIndex(usize),
    ClearCache,
    CacheCleared(u64),
    CacheSizeRefreshed(u64),
    BackgroundAuthRefreshed(Option<AuthSession>),
    EventOccurred(iced::Event, Id),
    WindowIdFound(Option<Id>),
    WindowMaximized(bool),
    ToggleCloseToTray,
    RestoreFromTray,
    ToggleTrayWindow,
    QuitApp,
    NoOp,
    SetAppTheme(AppTheme),
    ToggleIncognito,
    WatchSessionStarted(Option<(String, String, String)>),
    HeaderDragPressed,
    HeaderRightClicked,
    MinimizeMainWindow,
    ToggleMaximizeMainWindow,
    CloseMainWindow,
    StartMainWindowResize(PipResizeEdge),
    ToggleCustomTitlebar,
    ToggleTabTwoRows,
    ToggleSubscriptionsSidebar,
    SubscribedChannelsLoaded(Vec<innertube::SubscribedChannel>),
    CardHoverEnter(String),
    CardHoverExit(String),
    HoverPreviewStreamReady(String, Option<(String, Option<String>, f64)>),
    ToggleHoverPreviewMute,
    SeekHoverPreview(f32),
    SetAutoDeletePeriod(crate::config::AutoDeletePeriod),
    AutoDeleteFinished(usize, u64),
    AccountAvatarLoaded(String, image::Handle),
    OpenSettings,
    OpenLogin,
    CloseSettings,
    RequestDeleteAccount(String),
    CancelDeleteAccount,
    ConfirmDeleteAccount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaybackSource {
    LocalFile,
    Progressive,
    Remote,
}

#[derive(Debug, Clone)]
struct PendingProgressivePlayback {
    video_id: String,
    seek_ms: Option<u64>,
    auto_play: bool,
}

#[derive(Debug, Clone)]
pub struct BufferDownloadState {
    pub title: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub is_complete: bool,
    pub video_path: Option<PathBuf>,
    pub audio_path: Option<PathBuf>,
    pub started_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastIcon {
    VolumeHigh,
    VolumeLow,
    VolumeMute,
    Check,
    None,
}

#[derive(Debug, Clone)]
pub struct ToastState {
    pub icon: ToastIcon,
    pub text: String,
    pub created_at: std::time::Instant,
}

#[derive(Debug, Clone)]
pub struct TabDragState {
    pub tab_idx: usize,
    pub start_x: f32,
    pub current_x: f32,
    pub has_moved: bool,
}

#[derive(Debug, Clone)]
pub struct ActiveWatchSession {
    pub video_id: String,
    pub cpn: String,
    pub watchtime_url: String,
    pub duration_secs: f64,
    pub last_reported_secs: f64,
    pub last_heartbeat_instant: std::time::Instant,
}

#[allow(dead_code)]
pub struct MitubApp {
    config: AppConfig,
    active_watch_session: Option<ActiveWatchSession>,
    auth_session: Arc<RwLock<AuthSession>>,
    innertube: Arc<InnerTubeClient>,
    buffer_downloads: HashMap<String, BufferDownloadState>,
    cached_videos: Vec<(String, String, u64, i64)>,
    search_hovered: bool,
    power_manager: Arc<PowerManager>,
    power_profile: PowerProfile,
    player: Option<Arc<WaylandZeroCopyPlayer>>,
    live_chat: Arc<LiveChatManager>,
    current_view: ViewMode,
    previous_view: ViewMode,
    navigation_history: Vec<ViewMode>,
    search_query: String,
    search_input_focused: bool,
    search_request_id: u64,
    last_cursor_pos: Option<iced::Point>,
    suggestions: Vec<String>,
    show_suggestions: bool,
    tabs: Vec<ui::VideoTab>,
    active_tab_idx: Option<usize>,
    playback_queue: Vec<VideoCard>,
    autoplay_next: bool,
    home_videos: Vec<VideoCard>,
    cached_home_feed: Vec<VideoCard>,
    cached_subscriptions: Vec<VideoCard>,
    cached_history: Vec<VideoCard>,
    subscriptions_loaded_at: Option<std::time::Instant>,
    history_loaded_at: Option<std::time::Instant>,
    subscriptions_refreshing: bool,
    history_refreshing: bool,
    watch_details: Option<Arc<WatchDetails>>,
    channel_details: Option<ChannelDetails>,
    selected_channel_tab: usize,
    osd_state: OsdState,
    theater_mode: bool,
    is_fullscreen: bool,
    description_expanded: bool,
    is_ctrl_pressed: bool,
    chat_collapsed: bool,
    show_auth_modal: bool,
    settings_modal_anim: Option<std::time::Instant>,
    show_account_switcher: bool,
    accounts_manifest: crate::accounts::AccountsManifest,
    account_avatar_handles: HashMap<String, image::Handle>,
    logged_in_accounts: std::collections::HashSet<String>,
    pending_account_delete: Option<(String, String)>,
    selected_settings_tab: ui::SettingsCategory,
    auth_cookie_input: String,
    auth_status: String,
    session_expired: bool,
    user_avatar_url: Option<String>,
    user_avatar_handle: Option<image::Handle>,
    user_display_name: Option<String>,
    live_messages: Vec<ChatMessage>,
    thumbnail_cache: HashMap<String, image::Handle>,
    blurred_thumbnails: HashMap<String, image::Handle>,
    blurred_posters: HashMap<String, image::Handle>,
    tab_cached_frames: HashMap<String, image::Handle>,
    tab_details_cache: HashMap<String, Arc<WatchDetails>>,
    is_loading_more_feed: bool,
    thumbnail_order: std::collections::VecDeque<String>,
    in_flight_thumbnails: std::collections::HashSet<String>,
    active_subtitles: Vec<innertube::SubtitleCue>,
    watch_scroll_y: f32,
    last_watch_thumb_check_y: f32,
    saved_volume: f32,
    last_pip_toggle: Option<std::time::Instant>,
    volume_wheel_accum: f32,
    main_window_id: Option<Id>,
    pip_window_id: Option<Id>,
    pip_surface_handle: usize,
    pip_watch_details: Option<Arc<innertube::WatchDetails>>,
    pip_window_size: (f32, f32),
    last_pip_video_dims: (u32, u32),
    last_pip_resize_edge: Option<PipResizeEdge>,
    pip_cursor_hovered: bool,
    pip_cursor_pos: Option<iced::Point>,
    main_window_handles: (usize, usize),
    seek_suppress_until: Option<std::time::Instant>,
    is_seeking_drag: bool,
    window_size: (f32, f32),
    is_maximized: bool,
    is_window_focused: bool,
    focused_window: Option<Id>,
    current_request_id: u64,
    view_transition_start: Option<std::time::Instant>,
    view_transition_alpha: f32,
    view_fade_start: Option<std::time::Instant>,
    view_fade_alpha: f32,
    fullscreen_anim: Option<(std::time::Instant, bool, (f32, f32, f32, f32))>,
    is_page_loading: bool,
    live_chat_poll_tick: u32,
    playing_video_id: Option<String>,
    video_started_at: Option<std::time::Instant>,
    playback_retry_count: u8,
    recently_autoplayed: Vec<String>,
    description_content: iced::widget::text_editor::Content,
    last_snapshot_frame_ids: HashMap<String, u64>,
    last_progress_pos_sec: u64,
    last_session_save_secs: u64,
    toast_state: Option<ToastState>,
    tab_opened_anim: Option<(usize, std::time::Instant)>,
    tab_shake_anim: Option<(usize, std::time::Instant)>,
    hovered_tab: Option<(usize, std::time::Instant)>,
    current_cache_size_bytes: u64,
    closed_tabs_history: std::collections::VecDeque<ui::VideoTab>,
    tabs_scroll_x: f32,
    tabs_max_scroll_x: f32,
    tabs_viewport_width: f32,
    tabs_first_row_width: f32,
    tab_two_rows_progress: f32,
    tab_second_row_target: bool,
    tabs_scroll_reset_pending: bool,
    last_memory_trim: std::time::Instant,
    inactive_tab_osd_state: OsdState,
    auto_pip_triggered_by_unfocus: bool,
    is_window_minimized: bool,
    is_window_hidden: bool,
    cursor_hidden_fullscreen: bool,
    suppress_autoplay_on_launch: bool,
    playing_from_local: bool,
    progressive_streams: HashMap<String, (String, Option<String>)>,
    progressive_playing_id: Option<String>,
    pending_progressive_playback: Option<PendingProgressivePlayback>,
    search_anim: Option<(f32, f32, std::time::Instant, f32)>,
    search_hover_exit_at: Option<std::time::Instant>,
    search_focus_glow: f32,
    profile_hovered: bool,
    profile_anim: Option<(f32, f32, std::time::Instant, f32)>,
    last_header_click: Option<std::time::Instant>,
    header_drag_pending: Option<(std::time::Instant, iced::Point)>,
    tab_drag: Option<TabDragState>,
    subscribed_channels: Vec<innertube::SubscribedChannel>,
    card_tints: HashMap<String, iced::Color>,
    hovered_card_id: Option<String>,
    hover_anim_card_id: Option<String>,
    hover_started_at: Option<std::time::Instant>,
    hover_anim_progress: f32,
    hover_preview_requested_id: Option<String>,
    hover_preview_player: Option<player::HoverPreviewPlayer>,
    hover_preview_video_id: Option<String>,
    hover_preview_muted: bool,
    hover_preview_frame: Option<image::Handle>,
    hover_preview_pos: f64,
    hover_preview_dur: f64,
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn get_ipc_port() -> u16 {
    use std::hash::{Hash, Hasher};
    let username = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "default".to_string());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    username.hash(&mut hasher);
    let hash = hasher.finish();
    45000 + (hash % 10000) as u16
}

fn try_send_to_existing_instance(arg: &str) -> bool {
    use std::io::Write;
    let port = get_ipc_port();
    if let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_millis(300),
    ) {
        let msg = format!("{}\n", arg.trim());
        if stream.write_all(msg.as_bytes()).is_ok() {
            let _ = stream.flush();
            return true;
        }
    }
    false
}

fn ipc_url_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(10, |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
        use iced::futures::SinkExt;
        use tokio::io::AsyncReadExt;

        let port = get_ipc_port();
        let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[Mitub IPC] Could not bind local IPC listener on port {port}: {e}");
                return;
            }
        };

        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = vec![0u8; 2048];
            if let Ok(n) = socket.read(&mut buf).await {
                if n > 0 {
                    let content = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                    let _ = output.send(Message::IpcUrlReceived(content)).await;
                }
            }
        }
    })
}

fn tray_action_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(10, |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
        use iced::futures::SinkExt;
        let mut rx = crate::tray::start_tray_service();
        loop {
            match rx.recv().await {
                Ok(action) => {
                    match action {
                        crate::tray::TrayAction::Toggle => {
                            let _ = output.send(Message::ToggleTrayWindow).await;
                        }
                        crate::tray::TrayAction::Restore => {
                            let _ = output.send(Message::RestoreFromTray).await;
                        }
                        crate::tray::TrayAction::PlayPause => {
                            let _ = output.send(Message::PlayPauseToggle).await;
                        }
                        crate::tray::TrayAction::Stop => {
                            let _ = output.send(Message::StopPlayback).await;
                        }
                        crate::tray::TrayAction::Quit => {
                            let _ = output.send(Message::QuitApp).await;
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

fn frame_ready_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::futures::stream::unfold((), |_| async {
        crate::player::FRAME_NOTIFY.notified().await;
        Some((Message::VideoFrameReady, ()))
    })
}

fn ensure_kwin_pip_rule(saved_pos: Option<(f32, f32)>, _saved_size: Option<(f32, f32)>) {
    let Some(home) = dirs::home_dir() else { return };
    let path = home.join(".config/kwinrulesrc");
    let content = fs::read_to_string(&path).unwrap_or_default();

    let rule_section = "[mitub-pip]";
    let pos_line = match saved_pos {
        Some((x, y)) => format!("position={},{}\npositionrule=3\n", x.round() as i32, y.round() as i32),
        None => "positionrule=3\n".to_string(),
    };
    let size_line = "";

    let rule_body = format!("\
[mitub-pip]
above=true
aboverule=3
acceptfocus=true
acceptfocusrule=3
description=Oxide tube PiP
desktops=
desktopsrule=3
focusstealing=0
focusstealingrule=3
{pos_line}{size_line}title=PiP
titlematch=2
types=1
wmclass=tube-oxide
wmclassmatch=1");

    let mut new_content = String::new();
    let mut general_found = false;
    let mut order_updated = false;

    if content.contains(rule_section) {
        let mut in_pip_section = false;
        let mut pip_written = false;
        for line in content.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                if in_pip_section {
                    in_pip_section = false;
                }
                if t.eq_ignore_ascii_case("[mitub-pip]") {
                    in_pip_section = true;
                    new_content.push_str(&rule_body);
                    new_content.push('\n');
                    pip_written = true;
                    continue;
                }
            }
            if !in_pip_section {
                new_content.push_str(line);
                new_content.push('\n');
            }
        }
        if !pip_written {
            new_content.push_str(&rule_body);
            new_content.push('\n');
        }
    } else {
        for line in content.lines() {
            if line.trim() == "[General]" {
                general_found = true;
                new_content.push_str(line);
                new_content.push('\n');
                continue;
            }
            if general_found && (line.starts_with("Order=") || line.starts_with("order=")) && !order_updated {
                let (_, order_val) = line.split_once('=').unwrap_or(("", ""));
                let mut items: Vec<&str> = order_val.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                if !items.contains(&"mitub-pip") {
                    items.insert(0, "mitub-pip");
                }
                new_content.push_str(&format!("Order={}\n", items.join(",")));
                order_updated = true;
                continue;
            }
            new_content.push_str(line);
            new_content.push('\n');
        }

        if !general_found {
            new_content.push_str("\n[General]\nOrder=mitub-pip\n");
        } else if !order_updated {
            new_content.push_str("Order=mitub-pip\n");
        }

        new_content.push('\n');
        new_content.push_str(&rule_body);
        new_content.push('\n');
    }

    if fs::write(&path, new_content).is_ok() {
        let qdbus_bin = if std::path::Path::new("/usr/bin/qdbus6").exists() {
            "/usr/bin/qdbus6"
        } else {
            "qdbus"
        };
        let _ = std::process::Command::new(qdbus_bin)
            .args(["org.kde.KWin", "/KWin", "org.kde.KWin.reconfigure"])
            .output();
    }
}

fn get_kwin_pip_position() -> Option<(f32, f32)> {
    let home = dirs::home_dir()?;
    let content = fs::read_to_string(home.join(".config/kwinrulesrc")).ok()?;
    let mut in_mitub_pip = false;
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_mitub_pip = t.eq_ignore_ascii_case("[mitub-pip]");
        } else if in_mitub_pip && t.starts_with("position=") {
            let (_, val) = t.split_once('=')?;
            let (x_s, y_s) = val.split_once(',')?;
            let x: f32 = x_s.trim().parse().ok()?;
            let y: f32 = y_s.trim().parse().ok()?;
            return Some((x, y));
        }
    }
    None
}

fn query_kwin_pip_geometry() -> Option<((f32, f32), (f32, f32))> {
    let js = r#"
const clients = workspace.windowList();
for (let i = 0; i < clients.length; i++) {
    const w = clients[i];
    const isMitub = (w.resourceClass === "mitub" || (w.caption && (w.caption.indexOf("Mitub") !== -1 || w.caption.indexOf("Oxide") !== -1)));
    const isPip = (w.caption === "PiP") || (w.caption && w.caption.indexOf("PiP") !== -1 && w.frameGeometry.width < 1000);
    if (isPip) {
        console.info("MITUB_PIP_POS:" + Math.round(w.frameGeometry.x) + "," + Math.round(w.frameGeometry.y) + "," + Math.round(w.frameGeometry.width) + "," + Math.round(w.frameGeometry.height));
        break;
    }
}
"#;
    let tmp_path = std::env::temp_dir().join(format!("mitub_kwin_query_pip_{}.js", std::process::id()));
    if std::fs::write(&tmp_path, js).is_ok() {
        let qdbus_bin = if std::path::Path::new("/usr/bin/qdbus6").exists() {
            "/usr/bin/qdbus6"
        } else {
            "qdbus"
        };
        let _ = std::process::Command::new(qdbus_bin)
            .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", "mitub_query_pip"])
            .output();
        if let Ok(out) = std::process::Command::new(qdbus_bin)
            .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", tmp_path.to_str().unwrap_or(""), "mitub_query_pip"])
            .output()
        {
            let id_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !id_str.is_empty() {
                let script_path = format!("/Scripting/Script{id_str}");
                let _ = std::process::Command::new(qdbus_bin)
                    .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.run"])
                    .output();
                let _ = std::process::Command::new(qdbus_bin)
                    .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", "mitub_query_pip"])
                    .output();

                if let Ok(journal) = std::process::Command::new("journalctl")
                    .args(["--user", "-n", "20", "--no-pager"])
                    .output()
                {
                    let _ = std::fs::remove_file(&tmp_path);
                    let log_str = String::from_utf8_lossy(&journal.stdout);
                    for line in log_str.lines().rev() {
                        if let Some(pos_idx) = line.find("MITUB_PIP_POS:") {
                            let coords = &line[pos_idx + "MITUB_PIP_POS:".len()..];
                            let parts: Vec<&str> = coords.trim().split(',').collect();
                            if parts.len() >= 4 {
                                if let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                                    parts[0].trim().parse::<f32>(),
                                    parts[1].trim().parse::<f32>(),
                                    parts[2].trim().parse::<f32>(),
                                    parts[3].trim().parse::<f32>(),
                                ) {
                                    return Some(((x, y), (w, h)));
                                }
                            } else if parts.len() >= 2 {
                                if let (Ok(x), Ok(y)) = (parts[0].trim().parse::<f32>(), parts[1].trim().parse::<f32>()) {
                                    return Some(((x, y), (480.0, 270.0)));
                                }
                            }
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&tmp_path);
    }
    None
}

fn trigger_save_kwin_pip_position() {
    tokio::task::spawn_blocking(|| {
        if let Some((pos, size)) = query_kwin_pip_geometry() {
            let mut config = crate::config::AppConfig::load();
            config.pip_position = Some(pos);
            if size.0 >= 240.0 && size.1 >= 135.0 {
                config.pip_size = Some(size);
            }
            config.save();
            ensure_kwin_pip_rule(Some(pos), Some(size));
        }
    });
}

fn activate_kwin_main_window() {
    std::thread::Builder::new()
        .name("kwin-activate-main".into())
        .spawn(|| {
            for delay in [0u64, 150u64, 350u64, 700u64] {
                if delay > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                let js = r#"
const clients = workspace.windowList();
for (let i = 0; i < clients.length; i++) {
    const w = clients[i];
    const isMitub = (w.resourceClass === "tube-oxide" || w.resourceClass === "Tube-oxide" || w.resourceClass === "mitub" || (w.caption && (w.caption.indexOf("Tube-oxide") !== -1 || w.caption.indexOf("Oxide") !== -1 || w.caption.indexOf("Mitub") !== -1)));
    const isPip = w.caption === "PiP" || (w.caption && w.caption.indexOf("PiP") !== -1 && w.frameGeometry.width < 1000);
    if (isMitub && !isPip) {
        try { w.minimized = false; } catch(e) {}
        try { workspace.activeWindow = w; } catch(e) {}
        try { if (workspace.raiseWindow) workspace.raiseWindow(w); } catch(e) {}
    }
}
"#;
                let tmp_path = std::env::temp_dir().join(format!("mitub_kwin_activate_{}.js", std::process::id()));
                if std::fs::write(&tmp_path, js).is_ok() {
                    let qdbus_bin = if std::path::Path::new("/usr/bin/qdbus6").exists() {
                        "/usr/bin/qdbus6"
                    } else {
                        "qdbus"
                    };
                    let _ = std::process::Command::new(qdbus_bin)
                        .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", "mitub_activate_helper"])
                        .output();
                    if let Ok(out) = std::process::Command::new(qdbus_bin)
                        .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", tmp_path.to_str().unwrap_or(""), "mitub_activate_helper"])
                        .output()
                    {
                        let id_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !id_str.is_empty() {
                            let script_path = format!("/Scripting/Script{id_str}");
                            let _ = std::process::Command::new(qdbus_bin)
                                .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.run"])
                                .output();
                            let _ = std::process::Command::new(qdbus_bin)
                                .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", "mitub_activate_helper"])
                                .output();
                        }
                    }
                    let _ = std::fs::remove_file(&tmp_path);
                }
            }
            // Fallback for X11 environments if wmctrl exists
            if std::path::Path::new("/usr/bin/wmctrl").exists() {
                let _ = std::process::Command::new("/usr/bin/wmctrl")
                    .args(["-x", "-a", "tube-oxide"])
                    .output();
                let _ = std::process::Command::new("/usr/bin/wmctrl")
                    .args(["-x", "-a", "mitub"])
                    .output();
            }
        })
        .ok();
}

fn enforce_kwin_pip_keep_above(saved_pos: Option<(f32, f32)>, saved_size: Option<(f32, f32)>) {
    std::thread::Builder::new()
        .name("kwin-pip-top".into())
        .spawn(move || {
            ensure_kwin_pip_rule(saved_pos, saved_size);

            let (target_x_str, target_y_str) = match saved_pos {
                Some((x, y)) => (format!("{x}"), format!("{y}")),
                None => ("null".to_string(), "null".to_string()),
            };
            let (target_w_str, target_h_str) = match saved_size {
                Some((w, h)) => (format!("{w}"), format!("{h}")),
                None => ("null".to_string(), "null".to_string()),
            };

            // Wait briefly for the Wayland surface to map in KWin, then enforce keepAbove & onAllDesktops & noBorder & geometry
            for (i, delay_ms) in [60u64, 220u64, 450u64].iter().enumerate() {
                std::thread::sleep(std::time::Duration::from_millis(*delay_ms));
                let apply_position = i == 0;
                let js = format!(r#"
const clients = workspace.windowList();
for (let i = 0; i < clients.length; i++) {{
    const w = clients[i];
    const isMitub = (w.resourceClass === "mitub" || (w.caption && (w.caption.indexOf("Mitub") !== -1 || w.caption.indexOf("Oxide") !== -1)));
    const isPip = (w.caption === "PiP") || (w.caption && w.caption.indexOf("PiP") !== -1 && w.frameGeometry.width < 1000);
    if (isPip) {{
        try {{ w.keepAbove = true; }} catch(e) {{}}
        try {{ w.onAllDesktops = true; }} catch(e) {{}}
        if ({apply_position}) {{
            try {{
                const ca = workspace.clientArea(0, w);
                let targetW = {target_w_str};
                let targetH = {target_h_str};
                if (targetW === null || targetH === null) {{
                    targetW = w.frameGeometry.width;
                    targetH = w.frameGeometry.height;
                }}
                let targetX = {target_x_str};
                let targetY = {target_y_str};
                if (targetX === null || targetY === null) {{
                    targetX = Math.round(ca.x + ca.width - targetW - 24);
                    targetY = Math.round(ca.y + ca.height - targetH - 24);
                }}
                w.frameGeometry = {{
                    x: targetX,
                    y: targetY,
                    width: targetW,
                    height: targetH
                }};
            }} catch(e) {{}}
        }}
    }}
}}
"#);
                let tmp_path = "/tmp/mitub_kwin_pip.js";
                if std::fs::write(tmp_path, js).is_ok() {
                    let qdbus_bin = if std::path::Path::new("/usr/bin/qdbus6").exists() {
                        "/usr/bin/qdbus6"
                    } else {
                        "qdbus"
                    };
                    let _ = std::process::Command::new(qdbus_bin)
                        .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", "mitub_pip_helper"])
                        .output();
                    if let Ok(out) = std::process::Command::new(qdbus_bin)
                        .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.loadScript", tmp_path, "mitub_pip_helper"])
                        .output()
                    {
                        let id_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !id_str.is_empty() {
                            let script_path = format!("/Scripting/Script{id_str}");
                            let _ = std::process::Command::new(qdbus_bin)
                                .args(["org.kde.KWin", &script_path, "org.kde.kwin.Script.run"])
                                .output();
                            let _ = std::process::Command::new(qdbus_bin)
                                .args(["org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting.unloadScript", "mitub_pip_helper"])
                                .output();
                        }
                    }
                }
            }
        })
        .ok();
}

fn is_hw_codec_supported(_codec: PreferredCodec) -> bool {
    // Under MPV, hardware decoding (VA-API / auto-safe) natively supports AV1, VP9, and H.264
    true
}

fn select_best_stream<'a>(streams: &'a [innertube::StreamQuality], config: &AppConfig) -> Option<&'a innertube::StreamQuality> {
    if streams.is_empty() {
        return None;
    }

    let max_target_height = config.preferred_resolution.max_height();

    // If preferred codec is AV1 but the system GPU lacks hardware AV1 decode,
    // automatically prefer VP9 to prevent stutter and software decoding OOM
    let effective_preferred = if config.preferred_codec == PreferredCodec::Av1 && !is_hw_codec_supported(PreferredCodec::Av1) {
        PreferredCodec::Vp9
    } else {
        config.preferred_codec
    };

    let matches_codec = |s: &innertube::StreamQuality, codec: PreferredCodec| -> bool {
        match codec {
            PreferredCodec::Av1 => s.codecs.starts_with("av01"),
            PreferredCodec::Vp9 => s.codecs.starts_with("vp9") || s.codecs.starts_with("vp09"),
            PreferredCodec::H264 => s.codecs.starts_with("avc1"),
        }
    };

    // 1. Preferred codec <= target resolution (highest resolution first)
    if let Some(stream) = streams
        .iter()
        .filter(|s| matches_codec(s, effective_preferred) && s.height <= max_target_height)
        .max_by_key(|s| (s.height, s.fps, s.bitrate))
    {
        return Some(stream);
    }

    // 2. Preferred codec any resolution (if only higher resolution available)
    if let Some(stream) = streams
        .iter()
        .filter(|s| matches_codec(s, effective_preferred))
        .max_by_key(|s| (s.height, s.fps, s.bitrate))
    {
        return Some(stream);
    }

    // 3. Fallback to alternative codecs <= target resolution
    let fallback_codecs = match effective_preferred {
        PreferredCodec::Av1 => [PreferredCodec::Vp9, PreferredCodec::H264],
        PreferredCodec::Vp9 => [PreferredCodec::H264, PreferredCodec::Av1],
        PreferredCodec::H264 => [PreferredCodec::Vp9, PreferredCodec::Av1],
    };

    for fb in fallback_codecs {
        if let Some(stream) = streams
            .iter()
            .filter(|s| matches_codec(s, fb) && s.height <= max_target_height)
            .max_by_key(|s| (s.height, s.fps, s.bitrate))
        {
            return Some(stream);
        }
    }

    // 4. Fallback to any codec <= target resolution
    if let Some(stream) = streams
        .iter()
        .filter(|s| s.height <= max_target_height)
        .max_by_key(|s| (s.height, s.fps, s.bitrate))
    {
        return Some(stream);
    }

    // 5. Ultimate fallback: best stream available
    streams.iter().max_by_key(|s| (s.height, s.fps, s.bitrate))
}

fn select_best_audio_stream<'a>(
    streams: &'a [innertube::StreamQuality],
    pref: crate::config::PreferredAudioLanguage,
) -> Option<&'a innertube::StreamQuality> {
    if streams.is_empty() {
        return None;
    }

    match pref {
        crate::config::PreferredAudioLanguage::Original => {
            streams
                .iter()
                .find(|s| s.is_default_audio || s.quality_label.to_lowercase().contains("original") || s.quality_label.to_lowercase().contains("default"))
                .or_else(|| streams.first())
        }
        crate::config::PreferredAudioLanguage::Spanish => {
            streams
                .iter()
                .find(|s| {
                    let id = s.audio_track_id.to_lowercase();
                    let ql = s.quality_label.to_lowercase();
                    id.starts_with("es") || ql.contains("español") || ql.contains("spanish")
                })
                .or_else(|| {
                    streams
                        .iter()
                        .find(|s| s.is_default_audio || s.quality_label.to_lowercase().contains("original") || s.quality_label.to_lowercase().contains("default"))
                })
                .or_else(|| streams.first())
        }
        crate::config::PreferredAudioLanguage::English => {
            streams
                .iter()
                .find(|s| {
                    let id = s.audio_track_id.to_lowercase();
                    let ql = s.quality_label.to_lowercase();
                    id.starts_with("en") || ql.contains("english") || ql.contains("inglés") || ql.contains("ingles")
                })
                .or_else(|| {
                    streams
                        .iter()
                        .find(|s| s.is_default_audio || s.quality_label.to_lowercase().contains("original") || s.quality_label.to_lowercase().contains("default"))
                })
                .or_else(|| streams.first())
        }
    }
}

fn extract_youtube_video_id(input: &str) -> Option<String> {
    let s = input.trim();
    if s.contains("youtube.com/watch") {
        if let Some(pos) = s.find("v=") {
            let rest = &s[pos + 2..];
            let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if id.len() >= 8 {
                return Some(id);
            }
        }
    } else if s.contains("youtu.be/") {
        if let Some(pos) = s.find("youtu.be/") {
            let rest = &s[pos + 9..];
            let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if id.len() >= 8 {
                return Some(id);
            }
        }
    } else if s.contains("youtube.com/shorts/") {
        if let Some(pos) = s.find("shorts/") {
            let rest = &s[pos + 7..];
            let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if id.len() >= 8 {
                return Some(id);
            }
        }
    }
    None
}

static ACTIVE_DOWNLOAD_VIDEO: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn set_active_download_video(id: Option<&str>) {
    if let Ok(mut guard) = ACTIVE_DOWNLOAD_VIDEO.lock() {
        *guard = id.map(|v| v.to_string());
    }
}

fn is_active_download_video(id: &str) -> bool {
    ACTIVE_DOWNLOAD_VIDEO
        .lock()
        .map(|guard| guard.as_deref() == Some(id))
        .unwrap_or(false)
}

async fn download_progressive_stream(
    http_client: reqwest::Client,
    stream_url: String,
    part_path: PathBuf,
    dest_path: PathBuf,
    state: Arc<progressive_server::ProgressiveFileState>,
    vid_id: String,
) -> Result<u64, String> {
    use iced::futures::StreamExt;
    use std::sync::atomic::Ordering;
    use tokio::io::AsyncWriteExt;

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(true)
        .open(&part_path)
        .await
        .map_err(|e| e.to_string())?;

    let mut downloaded = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    state.downloaded.store(downloaded, Ordering::Release);
    let mut total_size: u64 = state.total.load(Ordering::Acquire);
    let mut failed_attempts: u32 = 0;

    // Small ranged requests start producing playable bytes and progress
    // almost immediately even when the CDN throttles connections.
    const CHUNK_SIZE: u64 = 2 * 1024 * 1024;

    loop {
        if total_size > 0 && downloaded >= total_size {
            break;
        }
        if failed_attempts >= 6 {
            return Err(format!(
                "No se pudo continuar la descarga desde el byte {downloaded}"
            ));
        }

        let range_end = if total_size > 0 {
            (downloaded + CHUNK_SIZE - 1).min(total_size - 1)
        } else {
            downloaded + CHUNK_SIZE - 1
        };
        let range_header = format!("bytes={downloaded}-{range_end}");
        let chunk_start = downloaded;
        let requested_len = range_end - chunk_start + 1;

        let response = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            http_client
                .get(&stream_url)
                .header(reqwest::header::REFERER, "https://www.youtube.com/")
                .header(reqwest::header::ORIGIN, "https://www.youtube.com")
                .header(reqwest::header::RANGE, &range_header)
                .send(),
        )
        .await;

        let resp = match response {
            Err(_) => {
                failed_attempts += 1;
                eprintln!(
                    "[Mitub Download] Timeout pidiendo datos para {vid_id}; reintentando"
                );
                tokio::time::sleep(tokio::time::Duration::from_millis(
                    300 * failed_attempts as u64,
                ))
                .await;
                continue;
            }
            Ok(Err(e)) => {
                failed_attempts += 1;
                eprintln!("[Mitub Download] Error de red para {vid_id}: {e}; reintentando");
                tokio::time::sleep(tokio::time::Duration::from_millis(
                    300 * failed_attempts as u64,
                ))
                .await;
                continue;
            }
            Ok(Ok(resp))
                if resp.status().is_success()
                    || resp.status() == reqwest::StatusCode::PARTIAL_CONTENT =>
            {
                resp
            }
            Ok(Ok(resp))
                if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE =>
            {
                total_size = downloaded;
                state.total.store(total_size, Ordering::Release);
                break;
            }
            Ok(Ok(resp)) => {
                failed_attempts += 1;
                eprintln!(
                    "[Mitub Download] HTTP {} para {vid_id}; reintentando",
                    resp.status()
                );
                tokio::time::sleep(tokio::time::Duration::from_millis(
                    300 * failed_attempts as u64,
                ))
                .await;
                continue;
            }
        };

        let response_status = resp.status();

        // Learn the total size from the first ranged response instead of
        // paying for a separate HEAD request.
        if total_size == 0 {
            if let Some(content_range) = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
            {
                if let Some((_, total_str)) = content_range.split_once('/') {
                    total_size = total_str.trim().parse::<u64>().unwrap_or(0);
                }
            }
            if total_size == 0 && response_status == reqwest::StatusCode::OK {
                if let Some(len) = resp.content_length() {
                    total_size = chunk_start + len;
                }
            }
            if total_size > 0 {
                state.total.store(total_size, Ordering::Release);
            }
        }

        let mut stream = resp.bytes_stream();
        let mut wrote_any = false;
        let mut read_error: Option<String> = None;

        loop {
            let next = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                stream.next(),
            )
            .await;

            match next {
                Err(_) => {
                    read_error = Some("timeout leyendo datos".to_string());
                    break;
                }
                Ok(None) => break,
                Ok(Some(Err(e))) => {
                    read_error = Some(e.to_string());
                    break;
                }
                Ok(Some(Ok(bytes))) => {
                    if bytes.is_empty() {
                        continue;
                    }
                    file.write_all(&bytes).await.map_err(|e| e.to_string())?;
                    downloaded += bytes.len() as u64;
                    state.downloaded.store(downloaded, Ordering::Release);
                    wrote_any = true;

                    if total_size > 0 && downloaded >= total_size {
                        break;
                    }
                }
            }
        }

        if let Some(err) = read_error {
            if wrote_any {
                failed_attempts = 0;
            } else {
                failed_attempts += 1;
            }
            eprintln!(
                "[Mitub Download] {vid_id}: {err}; continuando desde {downloaded}"
            );
            tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;
            continue;
        }

        if total_size > 0 && downloaded >= total_size {
            break;
        }

        if total_size == 0 {
            if response_status != reqwest::StatusCode::PARTIAL_CONTENT {
                break;
            }
            if downloaded.saturating_sub(chunk_start) < requested_len {
                break;
            }
        }

        if !wrote_any {
            failed_attempts += 1;
            tokio::time::sleep(tokio::time::Duration::from_millis(400)).await;
            continue;
        }

        failed_attempts = 0;
    }

    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    // On Windows libmpv may still hold the old `.part` path open for a moment
    // while it drains the last bytes. Retry the rename briefly so the final
    // `.mp4` cache entry can be published without interrupting playback.
    let mut rename_error: Option<String> = None;
    for _ in 0..40 {
        match tokio::fs::rename(&part_path, &dest_path).await {
            Ok(_) => {
                rename_error = None;
                break;
            }
            Err(e) => {
                rename_error = Some(e.to_string());
                tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
            }
        }
    }
    if let Some(e) = rename_error {
        return Err(format!("No se pudo finalizar {vid_id}: {e}"));
    }
    if total_size == 0 {
        total_size = downloaded;
    }
    state.total.store(total_size, Ordering::Release);
    state.finished.store(true, Ordering::Release);
    Ok(downloaded)
}

fn start_full_buffer_task(
    innertube: Arc<InnerTubeClient>,
    video_id: String,
    initial_title: String,
    known_streams: Option<(String, Option<String>)>,
    priority: bool,
) -> Task<Message> {
    static FULL_BUFFER_SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    Task::run(
        iced::stream::channel(100, move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
            use iced::futures::SinkExt;
            use std::sync::atomic::{AtomicBool, Ordering};

            let cache_dir = crate::cache_manager::video_cache_dir();
            let _ = tokio::fs::create_dir_all(&cache_dir).await;

            if !initial_title.is_empty() && initial_title != video_id {
                crate::cache_manager::save_video_title(&video_id, &initial_title);
            }

            let v_dest = cache_dir.join(format!("{video_id}_video.mp4"));
            let a_dest = cache_dir.join(format!("{video_id}_audio.mp4"));
            let v_part = cache_dir.join(format!("{video_id}_video.part"));
            let a_part = cache_dir.join(format!("{video_id}_audio.part"));

            // Resolve streams first so we know whether a separate audio file
            // is expected; this avoids marking a video-only download complete
            // when the audio stream is still missing.
            let (v_url, a_url) = if let Some(streams) = known_streams {
                streams
            } else {
                match innertube.get_watch_details(&video_id).await {
                    Ok(details) => {
                        if details.is_live {
                            let _ = output.send(Message::FullBufferError(video_id, "Los videos en directo no se descargan en caché".to_string())).await;
                            return;
                        }
                        let title = details.title.clone();
                        if !title.is_empty() {
                            crate::cache_manager::save_video_title(&video_id, &title);
                            let _ = output.send(Message::FullBufferTitle(video_id.clone(), title)).await;
                        }
                        let v_stream = details
                            .video_streams
                            .iter()
                            .filter(|s| s.height <= 1080)
                            .max_by_key(|s| (s.height, s.fps, s.bitrate))
                            .or_else(|| details.video_streams.first());
                        let a_stream = select_best_audio_stream(&details.audio_streams, crate::config::PreferredAudioLanguage::Original);
                        match v_stream {
                            Some(v) => (v.url.clone(), a_stream.map(|a| a.url.clone())),
                            None => {
                                let _ = output.send(Message::FullBufferError(video_id, "No se encontraron streams disponibles".to_string())).await;
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        let _ = output.send(Message::FullBufferError(video_id, e.to_string())).await;
                        return;
                    }
                }
            };

            let has_separate_audio = a_url.is_some();
            let v_len_disk = tokio::fs::metadata(&v_dest).await.map(|m| m.len()).unwrap_or(0);
            let a_len_disk = tokio::fs::metadata(&a_dest).await.map(|m| m.len()).unwrap_or(0);
            let v_done_disk = v_dest.is_file() && v_len_disk > 1024;
            let a_done_disk = a_dest.is_file() && a_len_disk > 1024;
            let non_empty_part = |p: &PathBuf| {
                std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false)
            };
            let parts_clean = !non_empty_part(&v_part) && !non_empty_part(&a_part);

            if v_done_disk
                && (!has_separate_audio || a_done_disk)
                && parts_clean
            {
                let total = v_len_disk + if a_done_disk { a_len_disk } else { 0 };
                let _ = output.send(Message::FullBufferProgress(video_id.clone(), 100, total, total, 0)).await;
                let _ = output.send(Message::FullBufferComplete(
                    video_id,
                    v_dest,
                    if has_separate_audio || a_done_disk { Some(a_dest) } else { None },
                )).await;
                return;
            }

            // Reuse a finished video file when only the audio stream is
            // missing (for example after an interrupted previous attempt).
            let reuse_video = v_done_disk && has_separate_audio && !a_done_disk;
            if reuse_video {
                let _ = tokio::fs::remove_file(&v_part).await;
            }
            if !reuse_video && !v_part.exists() {
                let _ = tokio::fs::File::create(&v_part).await;
            }
            if has_separate_audio && !a_part.exists() {
                let _ = tokio::fs::File::create(&a_part).await;
            }

            // Background tab preloads are limited to two concurrent downloads,
            // but the video the user is currently watching always skips the
            // queue so playback never waits behind background tabs.
            let _download_permit: Option<tokio::sync::SemaphorePermit<'static>> = if priority {
                None
            } else {
                let mut permit: Option<tokio::sync::SemaphorePermit<'static>> = None;
                loop {
                    if is_active_download_video(&video_id) {
                        break;
                    }
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(500),
                        FULL_BUFFER_SEM.acquire(),
                    )
                    .await
                    {
                        Ok(Ok(p)) => {
                            permit = Some(p);
                            break;
                        }
                        Ok(Err(_)) => break,
                        Err(_) => {}
                    }
                }
                permit
            };

            let v_state = Arc::new(progressive_server::ProgressiveFileState::new(
                v_part.clone(),
                v_dest.clone(),
            ));
            if reuse_video {
                v_state.downloaded.store(v_len_disk, Ordering::Release);
                v_state.total.store(v_len_disk, Ordering::Release);
                v_state.finished.store(true, Ordering::Release);
            }
            let a_state = if has_separate_audio {
                Some(Arc::new(progressive_server::ProgressiveFileState::new(
                    a_part.clone(),
                    a_dest.clone(),
                )))
            } else {
                None
            };

            // Start the local progressive server and tell the app where to
            // point mpv. From here on playback reads the same bytes that the
            // downloader writes, so there is only one network fetch.
            let Some((v_local, a_local)) =
                progressive_server::start_progressive_server(v_state.clone(), a_state.clone()).await
            else {
                let _ = output
                    .send(Message::FullBufferError(
                        video_id,
                        "No se pudo iniciar el servidor local de reproducción".to_string(),
                    ))
                    .await;
                return;
            };
            let _ = output
                .send(Message::ProgressiveReady(
                    video_id.clone(),
                    v_local,
                    a_local,
                ))
                .await;

            const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0";
            let client = reqwest::Client::builder()
                .user_agent(UA)
                .connect_timeout(Duration::from_secs(8))
                .tcp_nodelay(true)
                .build()
                .unwrap_or_default();

            let mut progress_sender = output.clone();
            let progress_done = Arc::new(AtomicBool::new(false));
            let ticker_done = progress_done.clone();
            let ticker_video = v_state.clone();
            let ticker_audio = a_state.clone();
            let ticker_vid = video_id.clone();
            let ticker = tokio::spawn(async move {
                let mut last_bytes: u64 = 0;
                let mut last_time = std::time::Instant::now();
                loop {
                    if ticker_done.load(Ordering::Acquire) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    if ticker_done.load(Ordering::Acquire) {
                        break;
                    }
                    let vd = ticker_video.downloaded.load(Ordering::Acquire);
                    let vt = ticker_video.total.load(Ordering::Acquire);
                    let (ad, at) = match &ticker_audio {
                        Some(s) => (
                            s.downloaded.load(Ordering::Acquire),
                            s.total.load(Ordering::Acquire),
                        ),
                        None => (0, 0),
                    };
                    let done = vd.saturating_add(ad);
                    let total_known = vt > 0 && (!has_separate_audio || at > 0);
                    let total = if total_known { vt.saturating_add(at) } else { 0 };
                    let pct = if total > 0 {
                        (((done as f64 / total as f64) * 100.0).floor()).clamp(1.0, 99.0) as u8
                    } else {
                        1
                    };
                    let now = std::time::Instant::now();
                    let dt = now.duration_since(last_time).as_secs_f64();
                    let mut speed = 0u64;
                    if dt > 0.05 {
                        speed = ((done.saturating_sub(last_bytes) as f64) / dt) as u64;
                        last_bytes = done;
                        last_time = now;
                    }
                    let _ = progress_sender
                        .send(Message::FullBufferProgress(
                            ticker_vid.clone(),
                            pct,
                            done,
                            total,
                            speed,
                        ))
                        .await;
                }
            });

            let v_http = client.clone();
            let v_state_fut = v_state.clone();
            let v_part_fut = v_part.clone();
            let v_dest_fut = v_dest.clone();
            let vid_v = video_id.clone();
            let video_fut = async move {
                if reuse_video {
                    Ok(v_len_disk)
                } else {
                    download_progressive_stream(
                        v_http,
                        v_url,
                        v_part_fut,
                        v_dest_fut,
                        v_state_fut,
                        vid_v,
                    )
                    .await
                }
            };

            let a_http = client.clone();
            let a_state_fut = a_state.clone();
            let a_part_fut = a_part.clone();
            let a_dest_fut = a_dest.clone();
            let vid_a = video_id.clone();
            let audio_fut = async move {
                match (a_url, a_state_fut) {
                    (Some(url), Some(st)) => Some(
                        download_progressive_stream(
                            a_http,
                            url,
                            a_part_fut,
                            a_dest_fut,
                            st,
                            vid_a,
                        )
                        .await,
                    ),
                    _ => None,
                }
            };

            let (v_res, a_res) = tokio::join!(video_fut, audio_fut);
            progress_done.store(true, Ordering::Release);
            let _ = ticker.await;

            let v_bytes = match v_res {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("[Mitub Full Buffer Download Error for {video_id}]: {e}");
                    v_state.mark_failed();
                    if let Some(st) = &a_state {
                        st.mark_failed();
                    }
                    let _ = output
                        .send(Message::FullBufferError(
                            video_id,
                            format!("Error descargando video: {e}"),
                        ))
                        .await;
                    return;
                }
            };

            let mut a_bytes: u64 = 0;
            let final_a_dest = match a_res {
                Some(Ok(b)) => {
                    a_bytes = b;
                    Some(a_dest.clone())
                }
                Some(Err(e)) => {
                    eprintln!("[Mitub Full Buffer Audio Download Error for {video_id}]: {e}");
                    if let Some(st) = &a_state {
                        st.mark_failed();
                    }
                    let _ = output
                        .send(Message::FullBufferError(
                            video_id,
                            format!("Error descargando audio: {e}"),
                        ))
                        .await;
                    return;
                }
                None => None,
            };

            let _ = output
                .send(Message::FullBufferProgress(
                    video_id.clone(),
                    100,
                    v_bytes + a_bytes,
                    v_bytes + a_bytes,
                    0,
                ))
                .await;
            let _ = output
                .send(Message::FullBufferComplete(
                    video_id,
                    v_dest,
                    final_a_dest,
                ))
                .await;
        }),
        std::convert::identity,
    )
}

impl MitubApp {
    fn protected_video_ids(&self) -> Vec<String> {
        let mut protected: Vec<String> = self.tabs.iter().map(|t| t.video_id.clone()).collect();
        if let Some(v) = &self.playing_video_id {
            protected.push(v.clone());
        }
        for (id, st) in &self.buffer_downloads {
            if !st.is_complete && st.percent > 0 {
                protected.push(id.clone());
            }
        }
        protected
    }

    fn open_settings_modal(&mut self, category: ui::SettingsCategory) -> Task<Message> {
        self.show_account_switcher = false;
        self.selected_settings_tab = category;
        self.show_auth_modal = true;
        self.settings_modal_anim = Some(std::time::Instant::now());
        Task::perform(
            async move {
                tokio::task::spawn_blocking(crate::cache_manager::get_cache_size_bytes)
                    .await
                    .unwrap_or(0)
            },
            Message::CacheSizeRefreshed,
        )
    }

    fn account_avatar_tasks(&self) -> Task<Message> {
        let mut tasks: Vec<Task<Message>> = Vec::new();
        for account in &self.accounts_manifest.accounts {
            let Some(url) = account.avatar_url.clone() else {
                continue;
            };
            if url.is_empty() || self.account_avatar_handles.contains_key(&url) {
                continue;
            }
            let it = self.innertube.clone();
            let task_url = url.clone();
            tasks.push(Task::perform(
                async move {
                    let bytes = it.fetch_thumbnail_bytes(&url).await?;
                    tokio::task::spawn_blocking(move || {
                        let img = image_crate::load_from_memory(&bytes).ok()?;
                        let resized = img.thumbnail(72, 72);
                        let rgba = resized.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        Some(image::Handle::from_rgba(w, h, rgba.into_raw()))
                    })
                    .await
                    .ok()
                    .flatten()
                },
                move |handle| match handle {
                    Some(handle) => Message::AccountAvatarLoaded(task_url.clone(), handle),
                    None => Message::NoOp,
                },
            ));
        }
        Task::batch(tasks)
    }

    fn restart_for_account(&self, open_login: bool) -> Task<Message> {
        self.restart_for_account_with_toast(open_login, None)
    }

    fn restart_for_account_with_toast(
        &self,
        open_login: bool,
        toast: Option<&str>,
    ) -> Task<Message> {
        if let Ok(exe) = std::env::current_exe() {
            let mut command = std::process::Command::new(exe);
            // Never leak the previous instance's one-shot flags into the child:
            // otherwise every future switch keeps reopening the login modal.
            command
                .env("MITUB_NEW_INSTANCE", "1")
                .env_remove("MITUB_OPEN_LOGIN")
                .env_remove("MITUB_STARTUP_TOAST");
            if open_login {
                command.env("MITUB_OPEN_LOGIN", "1");
            }
            if let Some(toast) = toast {
                command.env("MITUB_STARTUP_TOAST", toast);
            }
            let _ = command.spawn();
        }
        std::process::exit(0);
    }

    /// Detects two profiles that logged into the same YouTube account and
    /// merges them, keeping the oldest profile (its tabs/history) and the
    /// freshest cookies. Returns a restart task when the active profile was
    /// the duplicate that got removed.
    fn merge_duplicate_accounts(&mut self) -> Option<Task<Message>> {
        let (keep, remove) = crate::accounts::find_duplicate_accounts()?;
        let active = crate::accounts::active_id();
        crate::accounts::merge_accounts(&keep.id, &remove.id);
        self.accounts_manifest = crate::accounts::manifest();
        if remove.id == active {
            Some(self.restart_for_account_with_toast(
                false,
                Some("Esa cuenta ya existía: se reutilizó el perfil guardado"),
            ))
        } else {
            None
        }
    }

    fn auto_delete_task(&self) -> Task<Message> {
        let Some(max_age_secs) = self.config.auto_delete_downloads.threshold_secs() else {
            return Task::none();
        };
        let protected = self.protected_video_ids();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    crate::cache_manager::delete_videos_older_than(max_age_secs, &protected)
                })
                .await
                .unwrap_or((0, 0))
            },
            |(deleted, freed)| Message::AutoDeleteFinished(deleted, freed),
        )
    }

    /// Prunes the video cache to the configured limit (protecting open tabs and the playing video) and re-measures it.
    fn prune_and_refresh_cache_task(&self) -> Task<Message> {
        let max_bytes = self.config.max_cache_size_bytes;
        let mut protected: Vec<String> = self.tabs.iter().map(|t| t.video_id.clone()).collect();
        if let Some(v) = &self.playing_video_id {
            protected.push(v.clone());
        }
        for (id, st) in &self.buffer_downloads {
            if !st.is_complete && st.percent > 0 {
                protected.push(id.clone());
            }
        }
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    crate::cache_manager::prune_cache_if_needed(max_bytes, &protected);
                    crate::cache_manager::get_cache_size_bytes()
                })
                .await
                .unwrap_or(0)
            },
            Message::CacheSizeRefreshed,
        )
    }

    pub fn new() -> (Self, Task<Message>) {
        // Collapse duplicate profiles before resolving the active account, so
        // the whole startup loads the surviving profile.
        let merged_duplicate = match crate::accounts::find_duplicate_accounts() {
            Some((keep, remove)) => crate::accounts::merge_accounts(&keep.id, &remove.id),
            None => false,
        };

        // Fast launch: load saved session from disk cache without blocking on Firefox SQLite
        let initial_session = AuthSession::load_from_disk().unwrap_or_else(|_| AuthSession::new());
        let is_authed = initial_session.is_authenticated();

        let auth_session = Arc::new(RwLock::new(initial_session));
        let innertube = Arc::new(InnerTubeClient::new(auth_session.clone()));
        let power_manager = Arc::new(PowerManager::new());
        let live_chat = Arc::new(LiveChatManager::new(auth_session.clone()));

        power_manager.start_listener();

        let ((saved_w, saved_h), saved_maximized) = load_window_state();
        let config = AppConfig::load();
        innertube.set_incognito(config.incognito_mode);
        ui::theme::set_amoled_mode(config.theme == AppTheme::Amoled);
        if config.close_to_tray {
            crate::tray::set_tray_visible(true);
        }
        let saved_tabs = config.saved_tabs.clone();
        let saved_active_idx = config.active_tab_idx;
        let saved_pip_size = config.pip_size;

        let window_settings = Settings {
            size: Size::new(saved_w, saved_h),
            min_size: Some(Size::new(800.0, 600.0)),
            #[cfg(target_os = "linux")]
            transparent: true,
            #[cfg(not(target_os = "linux"))]
            transparent: false,
            decorations: !config.custom_titlebar,
            icon: load_app_icon(),
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "tube-oxide".to_string(),
                ..Default::default()
            },
            ..Settings::default()
        };

        let (main_id, open_task) = window::open(window_settings);

        let mut osd_state = OsdState::default();
        osd_state.preferred_codec = config.preferred_codec;
        osd_state.preferred_resolution = config.preferred_resolution;
        if let Some(vol) = config.saved_volume {
            osd_state.volume = vol;
        }
        if let Some(true) = config.is_muted {
            osd_state.volume = 0.0;
        }

        let cached_avatar_url = config.cached_avatar_url.clone();
        let cached_user_name = config.cached_user_name.clone();

        let player = match WaylandZeroCopyPlayer::new_from_raw(0, 0) {
            Ok(p) => {
                println!("[MPV] Initialized native MPV player engine successfully");
                p.set_volume(osd_state.volume as f64);
                p.set_power_profile(PowerProfile::Ac);
                Some(Arc::new(p))
            }
            Err(e) => {
                eprintln!("[MPV] Error initializing player: {e}");
                None
            }
        };

        let app_autoplay = config.autoplay_next;
        let app_theater = config.theater_mode;
        let app_volume = config.saved_volume.unwrap_or(1.0);

        let mut app = Self {
            config,
            active_watch_session: None,
            auth_session,
            innertube: innertube.clone(),
            power_manager,
            power_profile: PowerProfile::Ac,
            player,
            live_chat,
            current_view: ViewMode::Home,
            previous_view: ViewMode::Home,
            navigation_history: Vec::new(),
            search_query: String::new(),
            search_input_focused: false,
            last_cursor_pos: None,
            suggestions: Vec::new(),
            show_suggestions: false,
            buffer_downloads: HashMap::new(),
            cached_videos: Vec::new(),
            search_hovered: false,
            tabs: saved_tabs.clone(),
            active_tab_idx: saved_active_idx,
            playback_queue: Vec::new(),
            autoplay_next: app_autoplay,
            home_videos: Vec::new(),
            cached_home_feed: Vec::new(),
            cached_subscriptions: Vec::new(),
            cached_history: Vec::new(),
            subscriptions_loaded_at: None,
            history_loaded_at: None,
            subscriptions_refreshing: false,
            history_refreshing: false,
            watch_details: None,
            channel_details: None,
            selected_channel_tab: 0,
            osd_state,
            theater_mode: app_theater,
            is_fullscreen: false,
            description_expanded: false,
            is_ctrl_pressed: false,
            chat_collapsed: false,
            show_auth_modal: false,
            settings_modal_anim: None,
            show_account_switcher: false,
            accounts_manifest: crate::accounts::manifest(),
            account_avatar_handles: HashMap::new(),
            logged_in_accounts: std::collections::HashSet::new(),
            pending_account_delete: None,
            selected_settings_tab: ui::SettingsCategory::Playback,
            auth_cookie_input: String::new(),
            session_expired: false,
            auth_status: if is_authed {
                "[OK] Sesion activa de YouTube".to_string()
            } else {
                "Modo invitado".to_string()
            },
            user_avatar_url: cached_avatar_url,
            user_avatar_handle: None,
            user_display_name: cached_user_name,
            live_messages: Vec::new(),
            thumbnail_cache: HashMap::new(),
            blurred_thumbnails: HashMap::new(),
            blurred_posters: HashMap::new(),
            tab_cached_frames: HashMap::new(),
            tab_details_cache: HashMap::new(),
            is_loading_more_feed: false,
            thumbnail_order: std::collections::VecDeque::new(),
            in_flight_thumbnails: std::collections::HashSet::new(),
            active_subtitles: Vec::new(),
            watch_scroll_y: 0.0,
            last_watch_thumb_check_y: 0.0,
            saved_volume: app_volume,
            last_pip_toggle: None,
            volume_wheel_accum: 0.0,
            main_window_id: Some(main_id),
            pip_window_id: None,
            pip_surface_handle: 0,
            pip_watch_details: None,
            pip_window_size: saved_pip_size.unwrap_or((480.0, 270.0)),
            last_pip_video_dims: (0, 0),
            last_pip_resize_edge: None,
            pip_cursor_hovered: true,
            pip_cursor_pos: None,
            main_window_handles: (0, 0),
            seek_suppress_until: None,
            is_seeking_drag: false,
            window_size: (saved_w, saved_h),
            is_maximized: saved_maximized,
            is_window_focused: true,
            focused_window: Some(main_id),
            current_request_id: 0,
            view_transition_start: Some(std::time::Instant::now()),
            view_transition_alpha: 1.0,
            view_fade_start: None,
            view_fade_alpha: 0.0,
            fullscreen_anim: None,
            is_page_loading: true,
            live_chat_poll_tick: 0,
            playing_video_id: None,
            video_started_at: None,
            playback_retry_count: 0,
            recently_autoplayed: Vec::new(),
            description_content: iced::widget::text_editor::Content::new(),
            last_snapshot_frame_ids: HashMap::new(),
            last_progress_pos_sec: 0,
            last_session_save_secs: 0,
            toast_state: None,
            tab_opened_anim: None,
            tab_shake_anim: None,
            hovered_tab: None,
            search_request_id: 0,
            current_cache_size_bytes: 0,
            closed_tabs_history: std::collections::VecDeque::with_capacity(5),
            tabs_scroll_x: 0.0,
            tabs_max_scroll_x: 0.0,
            tabs_viewport_width: 0.0,
            tabs_first_row_width: 0.0,
            tab_two_rows_progress: 0.0,
            tab_second_row_target: false,
            tabs_scroll_reset_pending: false,
            last_memory_trim: std::time::Instant::now(),
            inactive_tab_osd_state: OsdState::default(),
            auto_pip_triggered_by_unfocus: false,
            is_window_minimized: false,
            is_window_hidden: false,
            cursor_hidden_fullscreen: false,
            suppress_autoplay_on_launch: false,
            playing_from_local: false,
            progressive_streams: HashMap::new(),
            progressive_playing_id: None,
            pending_progressive_playback: None,
            search_anim: None,
            search_hover_exit_at: None,
            search_focus_glow: 0.0,
            profile_hovered: false,
            profile_anim: None,
            last_header_click: None,
            header_drag_pending: None,
            tab_drag: None,
            subscribed_channels: Vec::new(),
            card_tints: HashMap::new(),
            hovered_card_id: None,
            hover_anim_card_id: None,
            hover_started_at: None,
            hover_anim_progress: 0.0,
            hover_preview_requested_id: None,
            hover_preview_player: None,
            hover_preview_video_id: None,
            hover_preview_muted: true,
            hover_preview_frame: None,
            hover_preview_pos: 0.0,
            hover_preview_dur: 0.0,
        };

        // Initial tasks: fetch home feed & bind Wayland window pointers
        let it = innertube.clone();
        let home_task = Task::perform(
            async move { it.get_home_feed().await.map_err(|e| e.to_string()) },
            Message::HomeFeedLoaded,
        );

        let handle_task = window::run_with_handle(main_id, move |handle| {
            let surf_addr = match handle.as_raw() {
                RawWindowHandle::Wayland(h) => h.surface.as_ptr() as usize,
                _ => 0usize,
            };
            let disp_addr = if surf_addr != 0 {
                // Wayland >= 1.23 provides wl_proxy_get_display; dynamically look it up to support older distributions (Ubuntu 22.04/24.04)
                #[cfg(target_os = "linux")]
                unsafe {
                    let mut addr = 0usize;
                    let lib = libc::dlopen(b"libwayland-client.so.0\0".as_ptr() as *const libc::c_char, libc::RTLD_LAZY);
                    if !lib.is_null() {
                        let sym = libc::dlsym(lib, b"wl_proxy_get_display\0".as_ptr() as *const libc::c_char);
                        if !sym.is_null() {
                            let f: unsafe extern "C" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void = std::mem::transmute(sym);
                            addr = f(surf_addr as *mut std::ffi::c_void) as usize;
                        }
                        libc::dlclose(lib);
                    }
                    addr
                }
                #[cfg(not(target_os = "linux"))]
                {
                    0usize
                }
            } else {
                0usize
            };
            (disp_addr, surf_addr)
        })
        .map(|(disp, surf)| Message::WindowHandleAcquired(disp, surf));

        let open_task = open_task.map(|id| Message::WindowIdFound(Some(id)));

        let it_profile = innertube.clone();
        let profile_task = Task::perform(
            async move { it_profile.get_user_profile().await },
            |(url, name)| Message::UserProfileLoaded(url, name),
        );

        // Only import a browser session on a first run without saved cookies.
        // Auto-importing on every start would hijack the selected account (or
        // silently log a brand-new account into the browser's account).
        let skip_browser_sync = std::env::var_os("MITUB_OPEN_LOGIN").is_some()
            || crate::accounts::active_cookies_path().exists();
        let auth_task = if skip_browser_sync {
            Task::none()
        } else {
            Task::perform(
            async move {
                tokio::task::spawn_blocking(|| {
                    if let Ok(ff) = AuthSession::from_firefox() {
                        if ff.is_authenticated() {
                            return Some(ff);
                        }
                    }
                    // Chrome/Chromium users should also get a live session refresh.
                    if let Ok(cr) = AuthSession::from_chrome() {
                        if cr.is_authenticated() {
                            return Some(cr);
                        }
                    }
                    None
                })
                .await
                .ok()
                .flatten()
            },
            Message::BackgroundAuthRefreshed,
            )
        };

        // Measure the cache at startup. Never prune here: startup eviction was
        // silently deleting old downloads when the cache exceeded the limit.
        let cache_task = Task::perform(
            async move {
                tokio::task::spawn_blocking(crate::cache_manager::get_cache_size_bytes)
                    .await
                    .unwrap_or(0)
            },
            Message::CacheSizeRefreshed,
        );

        let auto_delete_task = if let Some(max_age_secs) = app.config.auto_delete_downloads.threshold_secs() {
            let protected: Vec<String> = app.config.saved_tabs.iter().map(|tab| tab.video_id.clone()).collect();
            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        crate::cache_manager::delete_videos_older_than(max_age_secs, &protected)
                    })
                    .await
                    .unwrap_or((0, 0))
                },
                |(deleted, freed)| Message::AutoDeleteFinished(deleted, freed),
            )
        } else {
            Task::none()
        };

        let it_subs = innertube.clone();
        let subs_sidebar_task = if app.config.show_subscriptions_sidebar {
            Task::perform(
                async move { it_subs.get_subscribed_channels().await },
                Message::SubscribedChannelsLoaded,
            )
        } else {
            Task::none()
        };

        let mut initial_tasks = vec![open_task, home_task, handle_task, profile_task, auth_task, cache_task, auto_delete_task, subs_sidebar_task];
        if let Some(cached_avatar) = &app.config.cached_avatar_url {
            let it = innertube.clone();
            let url = cached_avatar.clone();
            let avatar_task = Task::perform(
                async move {
                    if let Some(bytes) = it.fetch_thumbnail_bytes(&url).await {
                        tokio::task::spawn_blocking(move || {
                            if let Ok(img) = image_crate::load_from_memory(&bytes) {
                                let resized = img.thumbnail(96, 96);
                                let rgba = resized.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                Some(image::Handle::from_rgba(w, h, rgba.into_raw()))
                            } else {
                                None
                            }
                        })
                        .await
                        .ok()
                        .flatten()
                    } else {
                        None
                    }
                },
                |opt_handle| {
                    if let Some(handle) = opt_handle {
                        Message::UserAvatarDownloaded(handle)
                    } else {
                        Message::Tick
                    }
                },
            );
            initial_tasks.push(avatar_task);
        }
        if saved_maximized {
            initial_tasks.push(window::maximize(main_id, true));
        }

        if !saved_tabs.is_empty() {
            app.suppress_autoplay_on_launch = std::env::var_os("MITUB_AUTOPLAY").is_none();
            let active_idx = saved_active_idx.unwrap_or(0).min(saved_tabs.len().saturating_sub(1));
            app.active_tab_idx = Some(active_idx);
            let active_tab = &saved_tabs[active_idx];
            let vid = active_tab.video_id.clone();
            let saved_ms = active_tab.saved_pos_ms;

            app.current_view = ViewMode::Watch(vid.clone());
            app.osd_state.current_pos_secs = saved_ms / 1000;
            app.watch_details = Some(Arc::new(WatchDetails {
                video_id: vid.clone(),
                title: active_tab.title.clone(),
                channel_name: active_tab.channel_name.clone(),
                channel_id: String::new(),
                channel_avatar: String::new(),
                subscriber_count: String::new(),
                likes_str: String::new(),
                dislikes_str: String::new(),
                description: String::new(),
                published_date: String::new(),
                views_str: String::new(),
                is_live: false,
                is_subscribed: false,
                like_status: "INDIFFERENT".to_string(),
                live_chat_continuation: None,
                recommended_videos: Vec::new(),
                comments: Vec::new(),
                comments_continuation: None,
                video_streams: Vec::new(),
                audio_streams: Vec::new(),
                caption_tracks: Vec::new(),
                chapters: Vec::new(),
                parsed_desc_urls: Vec::new(),
                parsed_desc_timestamps: Vec::new(),
                videostats_playback_url: None,
                is_members_only: false,
                playability_error: None,
            }));

            // Restored cached videos start immediately from disk instead of
            // waiting for YouTube metadata to arrive.
            if let Some((v_file, a_file)) = app.sync_local_cache_state(&vid) {
                let v_str = format!("file://{}", v_file.to_string_lossy());
                let a_str = a_file.as_ref().map(|p| format!("file://{}", p.to_string_lossy()));
                let seek_ms = if saved_ms > 0 { Some(saved_ms) } else { None };
                let auto_play = !app.suppress_autoplay_on_launch;
                app.suppress_autoplay_on_launch = false;
                let _ = app.start_stream_playback(
                    &vid,
                    &v_str,
                    a_str.as_deref(),
                    seek_ms,
                    auto_play,
                    PlaybackSource::LocalFile,
                );
            }

            let it_watch = innertube.clone();
            let vid_copy = vid.clone();
            let req_id = app.current_request_id;
            initial_tasks.push(Task::perform(
                async move { it_watch.get_watch_details(&vid_copy).await.map_err(|e| e.to_string()) },
                move |res| Message::WatchDetailsLoaded(req_id, res),
            ));
            let poster_url = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", &vid);
            if let Some(poster_task) = app.queue_thumbnail_download(&poster_url) {
                initial_tasks.push(poster_task);
            }
            if let Some(blur_task) = app.queue_blurred_poster(&vid) {
                initial_tasks.push(blur_task);
            }
        }

        // Check if a direct video URL or ID was passed as a CLI argument on launch
        let cli_video_id = std::env::args().nth(1).and_then(|arg| {
            extract_youtube_video_id(&arg).or_else(|| {
                let trimmed = arg.trim();
                if trimmed.len() >= 10 && trimmed.len() <= 12 && trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                    Some(trimmed.to_string())
                } else {
                    None
                }
            })
        });

        if let Some(vid) = cli_video_id {
            let new_tab = ui::VideoTab {
                video_id: vid.clone(),
                title: "Cargando...".to_string(),
                channel_name: String::new(),
                saved_pos_ms: 0,
                thumbnail_url: format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", &vid),
            };
            app.tabs.push(new_tab);
            let new_idx = app.tabs.len() - 1;
            app.active_tab_idx = Some(new_idx);
            app.current_view = ViewMode::Watch(vid.clone());
            app.save_session();

            let it_watch = innertube.clone();
            let vid_copy = vid.clone();
            app.current_request_id = app.current_request_id.wrapping_add(1);
            let req_id = app.current_request_id;
            initial_tasks.push(Task::perform(
                async move { it_watch.get_watch_details(&vid_copy).await.map_err(|e| e.to_string()) },
                move |res| Message::WatchDetailsLoaded(req_id, res),
            ));
            let poster_url = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", &vid);
            if let Some(poster_task) = app.queue_thumbnail_download(&poster_url) {
                initial_tasks.push(poster_task);
            }
        }

        if std::env::var_os("MITUB_OPEN_LOGIN").is_some() {
            app.show_auth_modal = true;
            app.selected_settings_tab = ui::SettingsCategory::Account;
        }
        if merged_duplicate {
            app.toast_state = Some(ToastState {
                icon: ToastIcon::Check,
                text: "Se unificaron dos perfiles de la misma cuenta".to_string(),
                created_at: std::time::Instant::now(),
            });
        }
        if let Some(message) = std::env::var_os("MITUB_STARTUP_TOAST")
            .and_then(|value| value.into_string().ok())
            .filter(|message| !message.is_empty())
        {
            app.toast_state = Some(ToastState {
                icon: ToastIcon::Check,
                text: message,
                created_at: std::time::Instant::now(),
            });
        }
        // Consume the one-shot launch flags so child instances do not inherit
        // them and reopen the login modal on every account switch.
        std::env::remove_var("MITUB_OPEN_LOGIN");
        std::env::remove_var("MITUB_NEW_INSTANCE");
        std::env::remove_var("MITUB_STARTUP_TOAST");

        (app, Task::batch(initial_tasks))
    }

    pub fn open_main_window(&mut self) -> Task<Message> {
        let ((saved_w, saved_h), saved_maximized) = load_window_state();
        let window_settings = Settings {
            size: Size::new(saved_w, saved_h),
            min_size: Some(Size::new(800.0, 600.0)),
            #[cfg(target_os = "linux")]
            transparent: true,
            #[cfg(not(target_os = "linux"))]
            transparent: false,
            decorations: !self.config.custom_titlebar,
            icon: load_app_icon(),
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "tube-oxide".to_string(),
                ..Default::default()
            },
            ..Settings::default()
        };

        let (main_id, open_task) = window::open(window_settings);
        self.main_window_id = Some(main_id);
        self.focused_window = Some(main_id);
        self.is_window_focused = true;
        self.is_window_hidden = false;
        self.is_window_minimized = false;

        let handle_task = open_task
            .then(move |id| {
                window::run_with_handle(id, move |handle| {
                    let surf_addr = match handle.as_raw() {
                        RawWindowHandle::Wayland(h) => h.surface.as_ptr() as usize,
                        _ => 0usize,
                    };
                    let disp_addr = if surf_addr != 0 {
                        #[cfg(target_os = "linux")]
                        unsafe {
                            let mut addr = 0usize;
                            let lib = libc::dlopen(
                                b"libwayland-client.so.0\0".as_ptr() as *const libc::c_char,
                                libc::RTLD_LAZY,
                            );
                            if !lib.is_null() {
                                let sym = libc::dlsym(
                                    lib,
                                    b"wl_proxy_get_display\0".as_ptr() as *const libc::c_char,
                                );
                                if !sym.is_null() {
                                    let f: unsafe extern "C" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void =
                                        std::mem::transmute(sym);
                                    addr = f(surf_addr as *mut std::ffi::c_void) as usize;
                                }
                                libc::dlclose(lib);
                            }
                            addr
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            0usize
                        }
                    } else {
                        0usize
                    };
                    (disp_addr, surf_addr)
                })
            })
            .map(|(disp, surf)| Message::WindowHandleAcquired(disp, surf));

        let focus_task = window::gain_focus(main_id);
        let mut tasks = vec![handle_task, focus_task];
        if saved_maximized {
            tasks.push(window::maximize(main_id, true));
        }
        if let Some(player) = &self.player {
            player.set_rendering_active(true);
            self.sync_player_viewport();
        }
        activate_kwin_main_window();
        Task::batch(tasks)
    }

    /// Starts the blur-in phase when navigating to a new page whose content is loading.
    fn trigger_blur_loading(&mut self) {
        self.is_page_loading = true;
        self.view_transition_start = Some(std::time::Instant::now());
        self.view_transition_alpha = self.view_transition_alpha.max(0.38);
    }

    /// Starts the unblur-out phase (1.0 -> 0.0) when page content is ready to focus.
    fn trigger_unblur_transition(&mut self) {
        self.is_page_loading = false;
        self.view_transition_start = Some(std::time::Instant::now());
        self.view_transition_alpha = 1.0;
        self.trigger_view_fade();
    }

    /// Soft, one-shot fade-in for card grids when their content is ready.
    /// Only a single background-colored overlay is animated; no image work.
    fn trigger_view_fade(&mut self) {
        if matches!(
            self.current_view,
            ViewMode::Home | ViewMode::Subscriptions | ViewMode::History | ViewMode::Downloads
        ) {
            self.view_fade_start = Some(std::time::Instant::now());
            self.view_fade_alpha = 0.58;
        }
    }

    /// Captures a lightweight 480x270 snapshot of the currently playing video frame
    /// so that switching away to another tab preserves the exact last frame on return.
    fn snapshot_current_playing_frame(&mut self) {
        if let (Some(ref vid), Some(ref player)) = (&self.playing_video_id, &self.player) {
            if player.is_first_frame_rendered() {
                if let Some(frame) = player.get_current_frame() {
                    if let Some(&last_id) = self.last_snapshot_frame_ids.get(vid) {
                        if last_id == frame.frame_id && self.tab_cached_frames.contains_key(vid) {
                            return;
                        }
                    }
                    if let Some(handle) = frame.to_cached_snapshot_handle() {
                        if self.tab_cached_frames.len() >= 15 && !self.tab_cached_frames.contains_key(vid) {
                            let open_vids: std::collections::HashSet<&str> =
                                self.tabs.iter().map(|t| t.video_id.as_str()).collect();
                            self.tab_cached_frames.retain(|k, _| open_vids.contains(k.as_str()));
                        }
                        self.last_snapshot_frame_ids.insert(vid.clone(), frame.frame_id);
                        self.tab_cached_frames.insert(vid.clone(), handle);
                    }
                }
            }
        }
    }

    fn finish_active_watch_session(&mut self) {
        if let Some(session) = self.active_watch_session.take() {
            if !self.config.incognito_mode {
                let it = self.innertube.clone();
                let vid = session.video_id;
                let cpn = session.cpn;
                let wt_url = session.watchtime_url;
                let st = session.last_reported_secs;
                let et = self.osd_state.current_pos_secs as f64;
                let dur = session.duration_secs;
                tokio::spawn(async move {
                    it.report_watchtime_heartbeat(&vid, &cpn, &wt_url, st, et, dur, true).await;
                });
            }
        }
    }

    fn save_session(&mut self) {
        if self.config.incognito_mode {
            return;
        }
        if let (Some(cur_idx), Some(player)) = (self.active_tab_idx, &self.player) {
            if cur_idx < self.tabs.len()
                && player.is_first_frame_rendered()
                && self.playing_video_id.as_deref() == Some(self.tabs[cur_idx].video_id.as_str())
            {
                let pos = player.get_position_ms();
                let dur = player.get_duration_ms();
                if pos > 1000 && (dur == 0 || pos + 5000 < dur) {
                    self.tabs[cur_idx].saved_pos_ms = pos;
                }
            }
        }
        self.config.saved_tabs = self.tabs.clone();
        self.config.active_tab_idx = self.active_tab_idx;
        self.config.save_async();
    }

    fn queue_blurred_poster(&mut self, video_id: &str) -> Option<Task<Message>> {
        if video_id.is_empty() || self.blurred_posters.contains_key(video_id) {
            return None;
        }
        let vid = video_id.to_string();
        let poster_url = format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg");
        let it = self.innertube.clone();
        Some(Task::perform(
            async move {
                let bytes = it.fetch_thumbnail_bytes(&poster_url).await?;
                tokio::task::spawn_blocking(move || {
                    let img = image_crate::load_from_memory(&bytes).ok()?;
                    // Downscale to 96x54 + Gaussian blur(3.5) -> <0.8ms CPU & visually identical when bilinearly upscaled
                    let blurred = img.thumbnail(96, 54).blur(3.5).to_rgba8();
                    let (w, h) = blurred.dimensions();
                    Some((vid, image::Handle::from_rgba(w, h, blurred.into_raw())))
                })
                .await
                .ok()
                .flatten()
            },
            |opt| match opt {
                Some((vid, h)) => Message::BlurredPosterReady(vid, h),
                None => Message::ThumbnailFailed(String::new()),
            },
        ))
    }

fn apply_circular_mask(rgba: &mut image_crate::RgbaImage) {
    let (w, h) = rgba.dimensions();
    let cx = w as f32 / 2.0;
    let cy = h as f32 / 2.0;
    let radius = cx.min(cy);
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius - 1.0 {
                let factor = (radius + 0.5 - dist).clamp(0.0, 1.0);
                let p = rgba.get_pixel_mut(x, y);
                p[3] = (p[3] as f32 * factor).round() as u8;
            }
        }
    }
}

fn apply_squircle_mask(rgba: &mut image_crate::RgbaImage, radius: u32) {
    let (w, h) = rgba.dimensions();
    if radius == 0 || w < radius * 2 || h < radius * 2 {
        return;
    }
    let r_f = radius as f32;
    for y in 0..radius {
        for x in 0..radius {
            let dx = r_f - (x as f32 + 0.5);
            let dy = r_f - (y as f32 + 0.5);
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r_f - 1.0 {
                let factor = (r_f + 0.5 - dist).clamp(0.0, 1.0);
                // Top-Left
                let p_tl = rgba.get_pixel_mut(x, y);
                p_tl[3] = (p_tl[3] as f32 * factor).round() as u8;

                // Top-Right
                let p_tr = rgba.get_pixel_mut(w - 1 - x, y);
                p_tr[3] = (p_tr[3] as f32 * factor).round() as u8;

                // Bottom-Left
                let p_bl = rgba.get_pixel_mut(x, h - 1 - y);
                p_bl[3] = (p_bl[3] as f32 * factor).round() as u8;

                // Bottom-Right
                let p_br = rgba.get_pixel_mut(w - 1 - x, h - 1 - y);
                p_br[3] = (p_br[3] as f32 * factor).round() as u8;
            }
        }
    }
}

    fn compute_thumbnail_tint(rgba: &image_crate::RgbaImage) -> Option<iced::Color> {
        let raw = rgba.as_raw();
        if raw.len() < 64 {
            return None;
        }
        let mut r_sum: u64 = 0;
        let mut g_sum: u64 = 0;
        let mut b_sum: u64 = 0;
        let mut count: u64 = 0;

        let mut all_r: u64 = 0;
        let mut all_g: u64 = 0;
        let mut all_b: u64 = 0;
        let mut all_count: u64 = 0;

        // Sample every 16th pixel (~4000 samples on 360x202)
        for chunk in raw.chunks_exact(4).step_by(16) {
            if chunk[3] < 128 {
                continue;
            }
            let r = chunk[0] as u64;
            let g = chunk[1] as u64;
            let b = chunk[2] as u64;
            all_r += r;
            all_g += g;
            all_b += b;
            all_count += 1;

            let sum = r + g + b;
            if (45..=700).contains(&sum) {
                r_sum += r;
                g_sum += g;
                b_sum += b;
                count += 1;
            }
        }

        let (avg_r, avg_g, avg_b) = if count > 0 {
            (
                r_sum as f32 / (count as f32 * 255.0),
                g_sum as f32 / (count as f32 * 255.0),
                b_sum as f32 / (count as f32 * 255.0),
            )
        } else if all_count > 0 {
            (
                all_r as f32 / (all_count as f32 * 255.0),
                all_g as f32 / (all_count as f32 * 255.0),
                all_b as f32 / (all_count as f32 * 255.0),
            )
        } else {
            return None;
        };

        // Gently boost saturation/luminance so dark thumbnails still show a subtle YouTube-like ambient tint
        let mean = (avg_r + avg_g + avg_b) / 3.0;
        let boost = |c: f32| -> f32 {
            let sat = mean + (c - mean) * 1.45;
            sat.max(0.28).clamp(0.0, 1.0)
        };
        Some(iced::Color::from_rgb(boost(avg_r), boost(avg_g), boost(avg_b)))
    }

    fn stop_hover_preview(&mut self) {
        if let Some(p) = self.hover_preview_player.take() {
            p.stop();
        }
        self.hover_preview_video_id = None;
        self.hover_preview_requested_id = None;
        self.hover_preview_frame = None;
        self.hover_preview_pos = 0.0;
        self.hover_preview_dur = 0.0;
        self.hover_preview_muted = true;
    }

    fn queue_thumbnail_download(&mut self, url: &str) -> Option<Task<Message>> {
        self.queue_thumbnail_download_delayed(url, 0)
    }

    fn ensure_watch_thumbnails_queued(&mut self, details: &innertube::WatchDetails) -> Task<Message> {
        let mut tasks = Vec::new();
        for rec in &details.recommended_videos {
            if let Some(task) = self.queue_thumbnail_download(&rec.thumbnail_url) {
                tasks.push(task);
            }
        }
        if !details.channel_avatar.is_empty() {
            if let Some(task) = self.queue_thumbnail_download(&details.channel_avatar) {
                tasks.push(task);
            }
        }
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    fn queue_thumbnail_download_delayed(&mut self, url: &str, delay_ms: u64) -> Option<Task<Message>> {
        static THUMB_DECODE_SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
        if url.is_empty() || self.thumbnail_cache.contains_key(url) || self.in_flight_thumbnails.contains(url) {
            return None;
        }
        self.in_flight_thumbnails.insert(url.to_string());
        let it = self.innertube.clone();
        let target_url = url.to_string();
        let card_style = self.config.card_style;
        Some(Task::perform(
            async move {
                if delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                let bytes = it.fetch_thumbnail_bytes(&target_url).await;
                let is_avatar = target_url.contains("yt3.ggpht.com")
                    || target_url.contains("=s")
                    || target_url.contains("/channel/");
                if let Some(b) = bytes {
                    let _permit = THUMB_DECODE_SEM.acquire().await.ok();
                    let handles = tokio::task::spawn_blocking(move || {
                        let res = if let Ok(img) = image_crate::load_from_memory(&b) {
                            let (orig_w, orig_h) = (img.width(), img.height());
                            let is_square_avatar = is_avatar || (orig_w == orig_h && orig_w > 0);

                            let processed = if is_square_avatar {
                                if orig_w > 72 || orig_h > 72 {
                                    img.thumbnail(72, 72)
                                } else {
                                    img
                                }
                            } else if orig_w > 360 || orig_h > 202 {
                                img.thumbnail(360, 202)
                            } else {
                                img
                            };
                            let mut rgba = processed.to_rgba8();
                            let tint_color = if !is_square_avatar {
                                Self::compute_thumbnail_tint(&rgba)
                            } else {
                                None
                            };
                            if is_square_avatar {
                                Self::apply_circular_mask(&mut rgba);
                            } else if card_style == crate::config::CardStyle::Squircle {
                                let (w, _) = rgba.dimensions();
                                let radius = (w as f32 * (16.0 / 320.0)).round() as u32;
                                Self::apply_squircle_mask(&mut rgba, radius);
                            }
                            let (w, h) = rgba.dimensions();
                            drop(b);
                            let sharp_handle = image::Handle::from_rgba(w, h, rgba.into_raw());
                            (sharp_handle, None, tint_color)
                        } else {
                            (image::Handle::from_bytes(b), None, None)
                        };
                        res
                    })
                    .await
                    .ok();
                    (target_url, handles)
                } else {
                    (target_url, None)
                }
            },
            |(url, handles)| {
                if let Some((sharp, blurred, tint)) = handles {
                    Message::ThumbnailDownloaded(url, sharp, blurred, tint)
                } else {
                    Message::ThumbnailFailed(url)
                }
            },
        ))
    }

    fn current_video_aspect_ratio(&self) -> f32 {
        if let Some(player) = &self.player {
            let (vw, vh) = player.get_video_dims();
            if vw > 0 && vh > 0 {
                let r = vw as f32 / vh as f32;
                if r.is_finite() && r > 0.1 && r < 10.0 {
                    return r;
                }
            }
        }
        if let Some(details) = self.pip_watch_details.as_ref().or(self.watch_details.as_ref()) {
            let stream_opt = details
                .video_streams
                .iter()
                .find(|s| s.itag == self.osd_state.selected_quality_itag && s.width > 0 && s.height > 0)
                .or_else(|| details.video_streams.iter().find(|s| s.width > 0 && s.height > 0));
            if let Some(stream) = stream_opt {
                let r = stream.width as f32 / stream.height as f32;
                if r.is_finite() && r > 0.1 && r < 10.0 {
                    return r;
                }
            }
        }
        16.0 / 9.0
    }

    fn header_height(&self) -> f32 {
        let progress = if !self.tabs.is_empty()
            && (self.config.tab_two_rows || self.tab_two_rows_progress > 0.001)
        {
            self.tab_two_rows_progress
        } else {
            0.0
        };
        ui::header_height(self.config.custom_titlebar, self.is_maximized, progress)
    }

    /// Horizontal space available to the first tab row.
    fn tabs_layout_available_width(&self) -> f32 {
        let two_rows = self.config.tab_two_rows || self.tab_two_rows_progress > 0.001;
        if two_rows && self.tabs_first_row_width > 1.0 {
            return self.tabs_first_row_width;
        }
        let is_authed = self.auth_status.starts_with("[OK]");
        ui::tabs_available_width(
            self.window_size.0,
            self.current_search_bar_width(),
            is_authed,
            self.user_display_name.as_deref(),
            self.config.incognito_mode,
            self.config.custom_titlebar,
        )
    }

    /// True when the current tab set no longer fits in a single row and the
    /// optional second row must be shown.
    fn tab_second_row_wanted(&self) -> bool {
        if !self.config.tab_two_rows || self.tabs.is_empty() {
            return false;
        }
        let available = self.tabs_layout_available_width();
        let (_, row1) = ui::split_tabs_into_rows(
            &self.tabs,
            available,
            self.playing_video_id.as_deref(),
            self.osd_state.is_playing,
        );
        !row1.is_empty()
    }

    /// Approximate horizontal scroll offset that keeps the tab at `idx`
    /// visible, taking the optional two-row layout into account.
    fn tab_scroll_target(&self, idx: usize) -> f32 {
        if self.tabs.is_empty() || idx >= self.tabs.len() {
            return 0.0;
        }
        if !self.config.tab_two_rows {
            return (idx as f32 * 190.0).max(0.0);
        }

        let available = self.tabs_layout_available_width();
        let (row0, row1) = ui::split_tabs_into_rows(
            &self.tabs,
            available,
            self.playing_video_id.as_deref(),
            self.osd_state.is_playing,
        );
        // The first row never scrolls; only the overflow row does.
        if row1.is_empty() || row0.contains(&idx) {
            return 0.0;
        }
        let count = row0.len();
        if count == 0 {
            return 0.0;
        }
        let uniform = ((available - 6.0 * count.saturating_sub(1) as f32).max(0.0)
            / count as f32)
            .max(ui::MIN_TAB_WIDTH);
        let pos = row1.iter().position(|i| *i == idx).unwrap_or(0);
        let before = pos as f32 * (uniform + 6.0);
        let second_row_available = (self.window_size.0 - 24.0).max(80.0);
        (before + uniform * 0.5 - second_row_available * 0.5).max(0.0)
    }

    fn current_search_bar_width(&self) -> f32 {
        let is_expanded = self.search_hovered || self.search_input_focused;
        let target_w = if is_expanded { 300.0 } else { 145.0 };
        if let Some((from_w, to_w, inst, dur)) = self.search_anim {
            let elapsed = inst.elapsed().as_secs_f32();
            if elapsed < dur && dur > 0.001 {
                let t = (elapsed / dur).clamp(0.0, 1.0);
                // Quintic smoothstep (6t^5 - 15t^4 + 10t^3) for ultra-soft, organic start and finish
                let ease = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
                return from_w + (to_w - from_w) * ease;
            }
        }
        target_w
    }

    fn trigger_search_anim(&mut self, target_w: f32) {
        // Idempotence check: if already transitioning towards the same target, don't reset the timer!
        if let Some((_, current_target, _, _)) = self.search_anim {
            if (current_target - target_w).abs() < 1.0 {
                return;
            }
        }

        let cur_w = self.current_search_bar_width();
        if (cur_w - target_w).abs() < 1.0 {
            self.search_anim = None;
            return;
        }
        let dist = (target_w - cur_w).abs();
        let is_expanding = target_w > cur_w;
        // Luxurious ease-in-out pacing: 480ms for full expansion, 320ms for collapse
        let base_dur = if is_expanding { 0.48 } else { 0.32 };
        let dur = (base_dur * (dist / 155.0)).clamp(0.12, base_dur);
        self.search_anim = Some((cur_w, target_w, std::time::Instant::now(), dur));
    }

    fn current_profile_expand(&self) -> f32 {
        let target = if self.profile_hovered { 1.0 } else { 0.0 };
        if let Some((from, to, inst, dur)) = self.profile_anim {
            let elapsed = inst.elapsed().as_secs_f32();
            if elapsed < dur && dur > 0.001 {
                let t = (elapsed / dur).clamp(0.0, 1.0);
                // Quintic smoothstep: soft acceleration and settle.
                let ease = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
                return from + (to - from) * ease;
            }
        }
        target
    }

    fn trigger_profile_anim(&mut self, target: f32) {
        let current = self.current_profile_expand();
        if (current - target).abs() < 0.001 {
            self.profile_anim = None;
            return;
        }
        // Slightly slower when opening, quicker when collapsing.
        let duration = if target > current { 0.34 } else { 0.24 };
        self.profile_anim = Some((current, target, std::time::Instant::now(), duration));
    }

    fn find_video_title(&self, video_id: &str) -> String {
        if let Some(st) = self.buffer_downloads.get(video_id) {
            if !st.title.is_empty() && st.title != video_id {
                return st.title.clone();
            }
        }
        if let Some(d) = &self.watch_details {
            if d.video_id == video_id && !d.title.is_empty() {
                return d.title.clone();
            }
        }
        if let Some(t) = self.tabs.iter().find(|t| t.video_id == video_id) {
            if !t.title.is_empty() && t.title != "Video" && t.title != "Nueva pestaña" {
                return t.title.clone();
            }
        }
        if let Some(d) = self.tab_details_cache.get(video_id) {
            if !d.title.is_empty() {
                return d.title.clone();
            }
        }
        if let Some(v) = self.home_videos.iter().find(|v| v.video_id == video_id) {
            if !v.title.is_empty() {
                return v.title.clone();
            }
        }
        if let Some(t) = crate::cache_manager::get_video_title(video_id) {
            return t;
        }
        video_id.to_string()
    }

    /// Returns local file paths for a fully downloaded video, also refreshing
    /// `buffer_downloads` from disk so cached videos are always recognized (for
    /// example after restoring a session or switching tabs).
    fn sync_local_cache_state(&mut self, video_id: &str) -> Option<(PathBuf, Option<PathBuf>)> {
        if let Some(st) = self.buffer_downloads.get(video_id) {
            if st.is_complete {
                if let Some(v) = &st.video_path {
                    if v.is_file() && std::fs::metadata(v).map(|m| m.len() > 1024).unwrap_or(false) {
                        let audio = st.audio_path.as_ref().filter(|p| p.is_file()).cloned();
                        return Some((v.clone(), audio));
                    }
                }
            }
        }
        // Drop stale "complete" bookkeeping whose files disappeared before
        // falling back to the disk scan, so a new download can start again.
        if self
            .buffer_downloads
            .get(video_id)
            .map(|st| st.is_complete)
            .unwrap_or(false)
        {
            self.buffer_downloads.remove(video_id);
        }
        if let Some((v_path, a_path, size)) = crate::cache_manager::cached_video_paths(video_id) {
            let title = self.find_video_title(video_id);
            self.buffer_downloads.insert(
                video_id.to_string(),
                BufferDownloadState {
                    title,
                    percent: 100,
                    downloaded_bytes: size,
                    total_bytes: size,
                    speed_bytes_per_sec: 0,
                    is_complete: true,
                    video_path: Some(v_path.clone()),
                    audio_path: a_path.clone(),
                    started_at: unix_now(),
                },
            );
            return Some((v_path, a_path));
        }
        None
    }

    /// Single entry point to (re)launch mpv, keeping the playback source flags
    /// in sync so cached, progressive-local and remote streams don't fight.
    fn start_stream_playback(
        &mut self,
        video_id: &str,
        video_uri: &str,
        audio_uri: Option<&str>,
        seek_ms: Option<u64>,
        auto_play: bool,
        source: PlaybackSource,
    ) -> bool {
        if video_uri.is_empty() {
            self.osd_state.has_playback_error = true;
            return false;
        }
        let Some(player) = self.player.clone() else {
            return false;
        };
        let is_local_file = source == PlaybackSource::LocalFile;
        let is_progressive = source == PlaybackSource::Progressive;
        let is_local_transport = is_local_file || is_progressive;
        self.playing_video_id = Some(video_id.to_string());
        self.playback_retry_count = 0;
        self.osd_state.has_playback_error = false;
        self.osd_state.first_frame_rendered = false;
        self.osd_state.is_playing = auto_play;
        self.osd_state.is_fully_buffered = is_local_file;
        self.osd_state.is_buffering = !is_local_transport;
        self.osd_state.buffering_percent = if is_local_transport { 100 } else { 0 };
        self.playing_from_local = is_local_file;
        self.progressive_playing_id = if is_progressive { Some(video_id.to_string()) } else { None };
        self.video_started_at = if auto_play { Some(std::time::Instant::now()) } else { None };
        set_active_download_video(Some(video_id));
        let result = if auto_play {
            player.play_stream_with_seek(video_uri, audio_uri, seek_ms)
        } else {
            player.play_stream_with_seek_paused(video_uri, audio_uri, seek_ms)
        };
        if let Err(e) = result {
            eprintln!("[Playback Error] failed to launch stream: {e}");
            self.osd_state.has_playback_error = true;
            self.osd_state.is_playing = false;
            return false;
        }
        self.sync_player_viewport();
        true
    }

    /// Switches the currently playing remote stream to the local progressive
    /// endpoint (preserving position and play/pause state) when available.
    fn switch_to_progressive_if_needed(&mut self, video_id: &str) -> bool {
        let Some((v_url, a_url)) = self.progressive_streams.get(video_id).cloned() else {
            return false;
        };
        if self.playing_video_id.as_deref() != Some(video_id) {
            return false;
        }
        if self.playing_from_local || self.progressive_playing_id.as_deref() == Some(video_id) {
            return false;
        }
        let player = self.player.clone();
        let pos_ms = player.as_ref().map(|p| p.get_position_ms()).unwrap_or(0);
        let playing_now = player
            .as_ref()
            .map(|p| p.is_playing())
            .unwrap_or(self.osd_state.is_playing);
        let seek_ms = if pos_ms > 500 { Some(pos_ms) } else { None };
        self.start_stream_playback(
            video_id,
            &v_url,
            a_url.as_deref(),
            seek_ms,
            playing_now,
            PlaybackSource::Progressive,
        )
    }

    /// Falls back to the regular remote stream when a progressive download
    /// fails, so playback never stays stuck on a broken localhost endpoint.
    fn fallback_progressive_to_remote(
        &mut self,
        video_id: &str,
        seek_ms: Option<u64>,
        auto_play: bool,
    ) -> bool {
        self.progressive_streams.remove(video_id);
        self.progressive_playing_id = None;
        let details = self
            .watch_details
            .as_ref()
            .filter(|d| d.video_id == video_id)
            .cloned()
            .or_else(|| self.tab_details_cache.get(video_id).cloned());
        let Some(details) = details else {
            if self.playing_video_id.as_deref() == Some(video_id) {
                self.osd_state.has_playback_error = true;
            }
            return false;
        };
        let Some(stream) = select_best_stream(&details.video_streams, &self.config) else {
            if self.playing_video_id.as_deref() == Some(video_id) {
                self.osd_state.has_playback_error = true;
            }
            return false;
        };
        let v_uri = stream.playback_uri("v");
        let a_uri = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang)
            .map(|s| s.playback_uri("a"));
        if let Some(player) = &self.player {
            player.set_stream_buffer_profile(stream.height, self.power_profile);
        }
        self.start_stream_playback(
            video_id,
            &v_uri,
            a_uri.as_deref(),
            seek_ms,
            auto_play,
            PlaybackSource::Remote,
        )
    }

    fn compute_pip_aspect_size(&self, raw_w: f32, raw_h: f32, edge: Option<PipResizeEdge>) -> (f32, f32) {
        let ratio = self.current_video_aspect_ratio();
        let min_short = 135.0_f32;
        let max_w = 1920.0_f32;
        let max_h = 1080.0_f32;

        let drive_by_height = matches!(edge, Some(PipResizeEdge::Top | PipResizeEdge::Bottom));
        let (mut w, mut h) = if drive_by_height {
            let h = raw_h.max(min_short).min(max_h);
            let w = h * ratio;
            (w, h)
        } else {
            let min_w = if ratio < 1.0 { min_short } else { (min_short * ratio).max(220.0) };
            let w = raw_w.max(min_w).min(max_w);
            let h = w / ratio;
            (w, h)
        };

        if w > max_w {
            w = max_w;
            h = w / ratio;
        }
        if h > max_h {
            h = max_h;
            w = h * ratio;
        }
        let min_h = if ratio >= 1.0 { min_short } else { (min_short / ratio).max(220.0) };
        if h < min_h {
            h = min_h;
            w = h * ratio;
        }
        (w.round().max(1.0), h.round().max(1.0))
    }

    fn reset_watch_scroll_task(&mut self) -> Task<Message> {
        self.watch_scroll_y = 0.0;
        iced::widget::scrollable::scroll_to(
            iced::widget::scrollable::Id::new("watch_scrollable"),
            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    fn reset_home_scroll_task(&self) -> Task<Message> {
        iced::widget::scrollable::scroll_to(
            iced::widget::scrollable::Id::new("home_scrollable"),
            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    pub fn title(&self, id: Id) -> String {
        if Some(id) == self.pip_window_id || (self.main_window_id.is_some() && Some(id) != self.main_window_id) {
            return "PiP".to_string();
        }
        match &self.current_view {
            ViewMode::Watch(_) => {
                if let Some(details) = &self.watch_details {
                    if !details.title.is_empty() {
                        return format!("{} - Oxide tube", details.title);
                    }
                }
                "Oxide tube".to_string()
            }
            ViewMode::Channel(_) => {
                if let Some(channel) = &self.channel_details {
                    if !channel.title.is_empty() {
                        return format!("{} - Oxide tube", channel.title);
                    }
                }
                "Oxide tube".to_string()
            }
            ViewMode::Home => "Oxide tube".to_string(),
            ViewMode::Subscriptions => "Suscripciones - Oxide tube".to_string(),
            ViewMode::History => "Historial de reproducciones - Oxide tube".to_string(),
            ViewMode::Downloads => "Descargas - Oxide tube".to_string(),
            ViewMode::Playlists => "Playlists - Oxide tube".to_string(),
            _ => "Oxide tube".to_string(),
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BackgroundAuthRefreshed(opt_session) => {
                if let Some(new_session) = opt_session {
                    if let Ok(mut guard) = self.auth_session.try_write() {
                        *guard = new_session.clone();
                    }
                    self.innertube.set_session(new_session);
                    self.session_expired = false;
                    self.auth_status = "[OK] Sesion activa de YouTube".to_string();
                }
                Task::none()
            }

            Message::WindowIdFound(opt_id) => {
                if let Some(id) = opt_id {
                    self.main_window_id = Some(id);
                }
                Task::none()
            }

            Message::WindowHandleAcquired(disp_ptr, surf_ptr) => {
                if surf_ptr != 0 {
                    self.main_window_handles = (disp_ptr, surf_ptr);
                    if let Some(player) = &self.player {
                        if self.pip_window_id.is_some() {
                            player.update_handles(disp_ptr, 0);
                        } else {
                            player.update_handles(disp_ptr, surf_ptr);
                            self.sync_player_viewport();
                        }
                    } else {
                        match WaylandZeroCopyPlayer::new_from_raw(disp_ptr, surf_ptr) {
                            Ok(p) => {
                                let p_arc = Arc::new(p);
                                self.player = Some(p_arc.clone());
                                println!("[WaylandZeroCopy] libmpv Hardware Zero-Copy bound to wl_surface 0x{surf_ptr:x}, wl_display 0x{disp_ptr:x}");

                                if let Some(details) = self.watch_details.clone() {
                                    if let Some(stream) = select_best_stream(&details.video_streams, &self.config) {
                                        let vid = details.video_id.clone();
                                        let mut seek_target = None;
                                        if let Some(tab_idx) = self.active_tab_idx {
                                            if let Some(tab) = self.tabs.get(tab_idx) {
                                                if tab.video_id == details.video_id
                                                    && tab.saved_pos_ms > 0
                                                    && (stream.approx_duration_ms == 0
                                                        || tab.saved_pos_ms + 5000 < stream.approx_duration_ms)
                                                {
                                                    seek_target = Some(tab.saved_pos_ms);
                                                }
                                            }
                                        }
                                        let suppress_autoplay = self.suppress_autoplay_on_launch;
                                        self.suppress_autoplay_on_launch = false;
                                        let auto_play = !suppress_autoplay;
                                        if let Some((v_file, a_file)) = self.sync_local_cache_state(&vid) {
                                            self.pending_progressive_playback = None;
                                            let v_str = format!("file://{}", v_file.to_string_lossy());
                                            let a_str = a_file
                                                .as_ref()
                                                .map(|p| format!("file://{}", p.to_string_lossy()));
                                            let _ = self.start_stream_playback(
                                                &vid,
                                                &v_str,
                                                a_str.as_deref(),
                                                seek_target,
                                                auto_play,
                                                PlaybackSource::LocalFile,
                                            );
                                        } else if let Some((v_url, a_url)) = self.progressive_streams.get(&vid).cloned() {
                                            let (seek_ms, play_now) = if let Some(pending) = self
                                                .pending_progressive_playback
                                                .take()
                                                .filter(|p| p.video_id == vid)
                                            {
                                                (pending.seek_ms.or(seek_target), pending.auto_play)
                                            } else {
                                                (seek_target, auto_play)
                                            };
                                            let _ = self.start_stream_playback(
                                                &vid,
                                                &v_url,
                                                a_url.as_deref(),
                                                seek_ms,
                                                play_now,
                                                PlaybackSource::Progressive,
                                            );
                                        } else if self
                                            .pending_progressive_playback
                                            .as_ref()
                                            .map(|p| p.video_id == vid)
                                            .unwrap_or(false)
                                        {
                                            // Progressive download is starting; wait for ProgressiveReady.
                                        } else {
                                            let v_uri = stream.playback_uri("v");
                                            let a_uri = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang)
                                                .map(|a| a.playback_uri("a"));
                                            let _ = self.start_stream_playback(
                                                &vid,
                                                &v_uri,
                                                a_uri.as_deref(),
                                                seek_target,
                                                auto_play,
                                                PlaybackSource::Remote,
                                            );
                                        }
                                    }
                                }
                            }
                            Err(e) => eprintln!("[WaylandZeroCopy] Error initializing player: {e}"),
                        }
                    }
                    activate_kwin_main_window();
                }
                Task::none()
            }

            Message::PipHandleAcquired(disp_ptr, surf_ptr) => {
                crate::diagnostics::log_pip("Acquired", surf_ptr, "Wayland surface resolved for PiP window");
                if self.pip_window_id.is_none() {
                    return Task::none();
                }
                self.pip_surface_handle = surf_ptr;
                if let Some(player) = &self.player {
                    let (pw, ph) = self.pip_window_size;
                    player.set_underlay(true);
                    player.set_viewport(0, 0, pw as i32, ph as i32);
                    player.set_rendering_active(true);
                    if surf_ptr != 0 {
                        if disp_ptr != 0 {
                            player.update_handles(disp_ptr, 0);
                        }
                        let target_pos = if player.get_position_ms() > 0 {
                            player.get_position_ms()
                        } else {
                            self.osd_state.current_pos_secs * 1000
                        };
                        player.switch_surface(surf_ptr, Some(target_pos));
                    }
                }
                if surf_ptr != 0 {
                    enforce_kwin_pip_keep_above(self.config.pip_position, Some(self.pip_window_size));
                }
                Task::none()
            }

            Message::ClosePip => {
                let was_unfocused_auto = self.auto_pip_triggered_by_unfocus;
                self.auto_pip_triggered_by_unfocus = false;
                self.last_pip_toggle = Some(std::time::Instant::now());
                trigger_save_kwin_pip_position();
                if let Some(pip_id) = self.pip_window_id.take() {
                    self.config.save_async();
                    let closing_pip_surf = std::mem::replace(&mut self.pip_surface_handle, 0);
                    crate::diagnostics::log_pip("Close", closing_pip_surf, "Closing PiP and returning to main window");
                    let pip_vid = self.playing_video_id.clone();
                    if was_unfocused_auto {
                        if let Some(details) = self.pip_watch_details.take().or_else(|| self.watch_details.clone()) {
                            self.watch_details = Some(details.clone());
                            if !matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen) {
                                self.current_view = ViewMode::Watch(details.video_id.clone());
                            }
                        } else if let Some(ref vid) = pip_vid {
                            if !matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen) {
                                self.current_view = ViewMode::Watch(vid.clone());
                            }
                        }
                        if let Some(ref vid) = pip_vid {
                            if let Some(idx) = self.tabs.iter().position(|t| &t.video_id == vid) {
                                self.active_tab_idx = Some(idx);
                            }
                        }
                    } else {
                        self.pip_watch_details = None;
                    }
                    if let Some(player) = &self.player {
                        let (_main_disp, main_surf) = self.main_window_handles;
                        if main_surf != 0 && self.main_window_id.is_some() {
                            self.sync_player_viewport();
                            player.detach_surface_sync(closing_pip_surf, main_surf);
                        } else {
                            player.set_rendering_active(false);
                            player.detach_surface_sync(closing_pip_surf, 0);
                        }
                    }
                    return window::close(pip_id);
                }
                Task::none()
            }

            Message::RestoreFromPip => {
                crate::diagnostics::log_pip("Restore", 0, "Restoring main window from PiP via double-click");
                activate_kwin_main_window();
                let mut tasks = Vec::new();
                if let Some(main_id) = self.main_window_id {
                    self.focused_window = Some(main_id);
                    self.is_window_focused = true;
                    tasks.push(window::minimize(main_id, false));
                    tasks.push(window::gain_focus(main_id));
                } else {
                    tasks.push(self.update(Message::RestoreFromTray));
                }
                tasks.push(self.update(Message::ClosePip));
                return Task::batch(tasks);
            }

            Message::VideoFrameReady => {
                if !self.osd_state.first_frame_rendered {
                    if let Some(player) = &self.player {
                        if player.is_first_frame_rendered() {
                            self.osd_state.first_frame_rendered = true;
                        }
                    }
                }
                if let Some(pip_id) = self.pip_window_id {
                    let cur_dims = self.player.as_ref().map(|p| p.get_video_dims()).unwrap_or((0, 0));
                    if cur_dims.0 > 0 && cur_dims.1 > 0 && cur_dims != self.last_pip_video_dims {
                        self.last_pip_video_dims = cur_dims;
                        let (cur_w, cur_h) = self.pip_window_size;
                        let (tw, th) = self.compute_pip_aspect_size(cur_w, cur_h, None);
                        if (cur_w - tw).abs() > 1.5 || (cur_h - th).abs() > 1.5 {
                            self.pip_window_size = (tw, th);
                            if let Some(player) = &self.player {
                                player.set_viewport(0, 0, tw as i32, th as i32);
                            }
                            return window::resize(pip_id, Size::new(tw, th));
                        }
                    }
                }
                Task::none()
            }

            Message::Tick => {
                // Animate the optional second tab row (expand/contract).
                let row_target = self.tab_second_row_wanted();
                if row_target != self.tab_second_row_target {
                    self.tab_second_row_target = row_target;
                    self.tabs_scroll_x = 0.0;
                    self.tabs_max_scroll_x = 0.0;
                    self.tabs_viewport_width = 0.0;
                    self.tabs_first_row_width = 0.0;
                    self.tabs_scroll_reset_pending = true;
                }
                let progress_target = if row_target { 1.0 } else { 0.0 };
                if (self.tab_two_rows_progress - progress_target).abs() > 0.001 {
                    let delta = progress_target - self.tab_two_rows_progress;
                    let step = 0.16_f32.min(delta.abs());
                    self.tab_two_rows_progress += delta.signum() * step;
                    if (self.tab_two_rows_progress - progress_target).abs() <= 0.001 {
                        self.tab_two_rows_progress = progress_target;
                    }
                    self.sync_player_viewport();
                }


                if let Some((start, _)) = self.osd_state.play_pause_anim {
                    if start.elapsed().as_secs_f32() >= 0.50 {
                        self.osd_state.play_pause_anim = None;
                    }
                }

                if let Some(anim) = self.osd_state.seek_anim {
                    if anim.last_tap_time.elapsed().as_secs_f32() >= 0.65 {
                        self.osd_state.seek_anim = None;
                    }
                }

                if let Some((_, _, inst, dur)) = self.search_anim {
                    if inst.elapsed().as_secs_f32() >= dur {
                        self.search_anim = None;
                    }
                }

                if let Some((_, _, inst, dur)) = self.profile_anim {
                    if inst.elapsed().as_secs_f32() >= dur {
                        self.profile_anim = None;
                    }
                }

                // Smooth card hover animation & hover-to-play preview dwell/frame polling
                if self.hovered_card_id.is_some() {
                    if self.hover_anim_progress < 1.0 {
                        self.hover_anim_progress = (self.hover_anim_progress + 0.18).min(1.0);
                    }
                } else if self.hover_anim_progress > 0.0 {
                    self.hover_anim_progress = (self.hover_anim_progress - 0.14).max(0.0);
                    if self.hover_anim_progress <= 0.005 {
                        self.hover_anim_progress = 0.0;
                        self.hover_anim_card_id = None;
                    }
                }

                let mut hover_preview_task = Task::none();
                if matches!(self.current_view, ViewMode::Home) {
                    if let (Some(vid), Some(started)) = (&self.hovered_card_id, self.hover_started_at) {
                        if started.elapsed() >= std::time::Duration::from_millis(550)
                            && self.hover_preview_requested_id.as_deref() != Some(vid.as_str())
                        {
                            let target_vid = vid.clone();
                            self.hover_preview_requested_id = Some(target_vid.clone());
                            let it = self.innertube.clone();
                            hover_preview_task = Task::perform(
                                async move {
                                    let res = it.get_hover_preview_stream(&target_vid).await;
                                    (target_vid, res)
                                },
                                |(id, res)| Message::HoverPreviewStreamReady(id, res),
                            );
                        }
                    }
                    if let Some(preview_player) = &self.hover_preview_player {
                        if let Some(frame) = preview_player.latest_frame() {
                            self.hover_preview_frame = Some(frame);
                        }
                        let (pos, dur) = preview_player.position_and_duration();
                        self.hover_preview_pos = pos;
                        if dur > 0.0 {
                            self.hover_preview_dur = dur;
                        }
                    }
                } else if self.hover_preview_player.is_some() || self.hovered_card_id.is_some() {
                    self.hovered_card_id = None;
                    self.hover_started_at = None;
                    self.stop_hover_preview();
                }

                // Smooth illumination glow animation on click/focus
                let target_glow = if self.search_input_focused { 1.0 } else { 0.0 };
                if (self.search_focus_glow - target_glow).abs() > 0.005 {
                    let speed = 0.16;
                    self.search_focus_glow += (target_glow - self.search_focus_glow) * speed;
                    if (self.search_focus_glow - target_glow).abs() <= 0.005 {
                        self.search_focus_glow = target_glow;
                    }
                }

        if let Some(st) = &self.toast_state {
                    let max_d = if matches!(st.icon, ToastIcon::VolumeHigh | ToastIcon::VolumeLow | ToastIcon::VolumeMute) { 1.4 } else { 2.5 };
                    if st.created_at.elapsed().as_secs_f32() >= max_d {
                        self.toast_state = None;
                    }
                }

                if let Some(start) = self.view_transition_start {
                    let elapsed = start.elapsed().as_secs_f32();
                    if self.is_page_loading {
                        // Phase 1: Blur-in while page data is being fetched (smooth ramp 0.38 -> 1.0 over 140ms)
                        let ramp = (elapsed / 0.14_f32).clamp(0.0, 1.0);
                        // Gentle breathing between 0.88 and 1.0 while loading
                        let pulse = if elapsed > 0.14 {
                            0.94 + 0.06 * ((elapsed - 0.14) * 5.0).cos()
                        } else {
                            0.38 + 0.62 * (1.0 - (1.0 - ramp).powi(2))
                        };
                        self.view_transition_alpha = pulse.clamp(0.35, 1.0);
                        // Safety timeout so UI never stays blurred if a request hangs
                        if elapsed > 4.0 {
                            self.is_page_loading = false;
                            self.view_transition_start = Some(std::time::Instant::now());
                        }
                    } else {
                        // Phase 2: Unblur-out once page data arrives (smooth cubic decay 1.0 -> 0.0 over 280ms)
                        let duration = 0.28_f32;
                        if elapsed >= duration {
                            self.view_transition_alpha = 0.0;
                            self.view_transition_start = None;
                        } else {
                            let t = (elapsed / duration).clamp(0.0, 1.0);
                            self.view_transition_alpha = (1.0 - t).powi(3);
                        }
                    }
                }

                // Lightweight fade-in veil for Home / Subscriptions / History / Downloads.
                if let Some(start) = self.view_fade_start {
                    let duration = 0.18_f32;
                    let elapsed = start.elapsed().as_secs_f32();
                    if elapsed >= duration {
                        self.view_fade_alpha = 0.0;
                        self.view_fade_start = None;
                    } else {
                        let t = (elapsed / duration).clamp(0.0, 1.0);
                        let ease = t * t * (3.0 - 2.0 * t);
                        self.view_fade_alpha = (1.0 - ease) * 0.58;
                    }
                }

                if let Some((start, _, _)) = self.fullscreen_anim {
                    if start.elapsed().as_secs_f32() >= 0.22 {
                        self.fullscreen_anim = None;
                    }
                    self.sync_player_viewport();
                }

                self.osd_state.tick_visibility();

                // Publish full-download progress to the OSD so the player bar
                // shows it instead of mpv's bounded cache while downloading.
                let dl_vid = self.playing_video_id.clone().or_else(|| match &self.current_view {
                    ViewMode::Watch(v) => Some(v.clone()),
                    _ => None,
                });
                let dl_snapshot = dl_vid
                    .as_ref()
                    .and_then(|vid| self.buffer_downloads.get(vid))
                    .map(|s| {
                        (
                            s.percent,
                            s.is_complete,
                            s.speed_bytes_per_sec,
                            s.downloaded_bytes,
                            s.total_bytes,
                        )
                    });
                match dl_snapshot {
                    Some((pct, false, speed, done, total)) if pct > 0 && pct < 100 => {
                        self.osd_state.download_active = true;
                        self.osd_state.download_percent = pct;
                        self.osd_state.download_speed_bps = speed;
                        self.osd_state.download_done_bytes = done;
                        self.osd_state.download_total_bytes = total;
                    }
                    _ => {
                        self.osd_state.download_active = false;
                        self.osd_state.download_percent = 0;
                        self.osd_state.download_speed_bps = 0;
                        self.osd_state.download_done_bytes = 0;
                        self.osd_state.download_total_bytes = 0;
                    }
                }

                let player_opt = self.player.clone();
                if let Some(player) = player_opt {
                    let pos_ms = player.get_position_ms();
                    let dur_ms = player.get_duration_ms();
                    let buf_ms = player.get_buffered_pos_ms();
                    let seek_unsuppressed = match self.seek_suppress_until {
                        Some(until) => {
                            let now = std::time::Instant::now();
                            if now >= until {
                                self.seek_suppress_until = None;
                                true
                            } else {
                                let cur_sec = pos_ms / 1000;
                                if cur_sec.abs_diff(self.osd_state.current_pos_secs) <= 1 {
                                    self.seek_suppress_until = None;
                                    true
                                } else {
                                    false
                                }
                            }
                        }
                        None => true,
                    };
                    if seek_unsuppressed {
                        self.osd_state.current_pos_secs = pos_ms / 1000;
                    }
                    if dur_ms > 0 {
                        self.osd_state.duration_secs = dur_ms / 1000;
                    }
                    self.osd_state.buffered_pos_secs = (buf_ms / 1000).max(self.osd_state.current_pos_secs);
                    let is_playing = player.is_playing();
                    self.osd_state.is_playing = is_playing;
                    self.osd_state.first_frame_rendered = player.is_first_frame_rendered();
                    self.osd_state.is_buffering = player.is_buffering();
                    self.osd_state.buffering_percent = player.buffering_percent();
                    let in_watch = matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen);
                    let pip_active = self.pip_window_id.is_some();
                    self.power_manager.set_screensaver_inhibit((in_watch || pip_active) && is_playing);

                    // Watchdog for video load stall / error: prevent staying stuck on "Preparando video..."
                    // Local/progressive playback is fed by our own downloader and must not be
                    // replaced by a separate remote fetch.
                    if in_watch
                        && !self.osd_state.first_frame_rendered
                        && self.pending_progressive_playback.is_none()
                        && self.progressive_playing_id.is_none()
                        && !player.is_playing_local()
                    {
                        if let Some(started_at) = self.video_started_at {
                            let elapsed = started_at.elapsed();
                            let has_err = player.has_error();
                            let is_stalled = elapsed > Duration::from_secs(5)
                                && (!player.is_buffering() || player.buffering_percent() == 0);

                            if (has_err || is_stalled) && !self.osd_state.has_playback_error {
                                // First attempt: reload the same stream once. This
                                // recovers from a stalled CDN connection without
                                // changing codec quality unnecessarily.
                                if self.playback_retry_count == 0 {
                                    if let Some(details) = &self.watch_details {
                                        let cur_itag = self.osd_state.selected_quality_itag;
                                        let current_stream = details
                                            .video_streams
                                            .iter()
                                            .find(|s| s.itag == cur_itag)
                                            .or_else(|| select_best_stream(&details.video_streams, &self.config));
                                        if let Some(stream) = current_stream {
                                            let v_uri = stream.playback_uri("v");
                                            let a_uri = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang)
                                                .map(|s| s.playback_uri("a"));
                                            self.playback_retry_count = 1;
                                            self.video_started_at = Some(std::time::Instant::now());
                                            let seek_pos = if self.osd_state.current_pos_secs >= 1 {
                                                Some(self.osd_state.current_pos_secs * 1000)
                                            } else {
                                                None
                                            };
                                            eprintln!("[Watchdog] Reiniciando stream por posible conexión CDN colgada");
                                            if let Err(e) = player.play_stream_with_seek(&v_uri, a_uri.as_deref(), seek_pos) {
                                                eprintln!("[Watchdog] Falló el reintento: {e}");
                                            }
                                        }
                                    }
                                } else if let Some(details) = &self.watch_details {
                                    // Second attempt: switch to H.264 if the
                                    // selected stream was AV1/VP9.
                                    let cur_itag = self.osd_state.selected_quality_itag;
                                    let is_av1_or_vp9 = details.video_streams.iter().any(|s| {
                                        s.itag == cur_itag
                                            && (s.codecs.starts_with("av01")
                                                || s.codecs.starts_with("vp9")
                                                || s.codecs.starts_with("vp09"))
                                    });
                                    let h264_stream = details
                                        .video_streams
                                        .iter()
                                        .find(|s| s.codecs.starts_with("avc1") && s.height <= 1080);
                                    if is_av1_or_vp9 && h264_stream.is_some() {
                                        let stream = h264_stream.unwrap();
                                        self.osd_state.selected_quality_itag = stream.itag;
                                        self.osd_state.selected_quality_label = format!("{} (H264)", stream.quality_label);
                                        let v_uri = stream.playback_uri("v");
                                        let a_uri = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang).map(|s| s.playback_uri("a"));
                                        self.video_started_at = Some(std::time::Instant::now());
                                        self.playback_retry_count = 2;
                                        let seek_pos = if self.osd_state.current_pos_secs >= 1 {
                                            Some(self.osd_state.current_pos_secs * 1000)
                                        } else {
                                            None
                                        };
                                        if let Err(e) = player.play_stream_with_seek(&v_uri, a_uri.as_deref(), seek_pos) {
                                            eprintln!("[Watchdog] failed to play stream: {e}");
                                            self.osd_state.has_playback_error = true;
                                        }
                                    } else {
                                        self.osd_state.has_playback_error = true;
                                    }
                                } else {
                                    self.osd_state.has_playback_error = true;
                                }
                            }
                        }
                    } else if self.pending_progressive_playback.is_none()
                        && (self.progressive_playing_id.is_some() || player.is_playing_local())
                        && !self.osd_state.first_frame_rendered
                        && player.has_error()
                    {
                        self.osd_state.has_playback_error = true;
                    } else if self.osd_state.first_frame_rendered {
                        self.osd_state.has_playback_error = false;
                    }

                    let active_matches_playing = self
                        .watch_details
                        .as_ref()
                        .map(|d| self.playing_video_id.as_deref() == Some(d.video_id.as_str()))
                        .unwrap_or(false);

                    let cur_sec = pos_ms / 1000;
                    let last_sec = self.last_progress_pos_sec;
                    if self.osd_state.first_frame_rendered
                        && pos_ms > 1000
                        && seek_unsuppressed
                        && cur_sec.abs_diff(last_sec) >= 2
                    {
                        self.last_progress_pos_sec = cur_sec;
                        if let Some(ref playing_vid) = self.playing_video_id {
                            for tab in &mut self.tabs {
                                if &tab.video_id == playing_vid {
                                    if dur_ms > 5000 && pos_ms + 5000 >= dur_ms {
                                        tab.saved_pos_ms = 0;
                                    } else {
                                        tab.saved_pos_ms = pos_ms;
                                    }
                                }
                            }
                            if let Some(details) = self
                                .watch_details
                                .as_ref()
                                .filter(|d| &d.video_id == playing_vid)
                                .or_else(|| self.tab_details_cache.get(playing_vid))
                            {
                                let dur_str = if self.osd_state.duration_secs > 0 {
                                    ui::osd_controls::format_duration(self.osd_state.duration_secs)
                                } else {
                                    "00:00".to_string()
                                };
                                self.config.record_playback_progress(
                                    &details.video_id,
                                    &details.title,
                                    &details.channel_name,
                                    &details.channel_id,
                                    &details.channel_avatar,
                                    &dur_str,
                                    pos_ms,
                                );
                            }
                        }
                    }

                    // Periodic watchtime heartbeat to YouTube account history (~40-45s)
                    if is_playing && !self.config.incognito_mode {
                        if let Some(session) = &mut self.active_watch_session {
                            if self.playing_video_id.as_deref() == Some(&session.video_id) {
                                let elapsed_since_last = session.last_heartbeat_instant.elapsed();
                                let cur_secs = (pos_ms as f64) / 1000.0;
                                if elapsed_since_last >= Duration::from_secs(40) && cur_secs > session.last_reported_secs {
                                    let it = self.innertube.clone();
                                    let vid = session.video_id.clone();
                                    let cpn = session.cpn.clone();
                                    let wt_url = session.watchtime_url.clone();
                                    let st = session.last_reported_secs;
                                    let et = cur_secs;
                                    let dur = session.duration_secs;
                                    session.last_reported_secs = cur_secs;
                                    session.last_heartbeat_instant = std::time::Instant::now();
                                    tokio::spawn(async move {
                                        it.report_watchtime_heartbeat(&vid, &cpn, &wt_url, st, et, dur, false).await;
                                    });
                                }
                            }
                        }
                    }

                    let now_secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
                    let prev = self.last_session_save_secs;
                    if now_secs.saturating_sub(prev) >= 10 {
                        self.last_session_save_secs = now_secs;
                        self.save_session();
                    }

                    // Synchronize subtitles (O(log n) binary search via partition_point)
                    if self.osd_state.selected_caption_lang.is_some() && !self.active_subtitles.is_empty() {
                        let idx = self.active_subtitles.partition_point(|c| c.start_ms <= pos_ms);
                        let found = if idx > 0 {
                            let candidate = &self.active_subtitles[idx - 1];
                            if pos_ms <= candidate.start_ms + candidate.duration_ms {
                                Some(candidate)
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        if let Some(cue) = found {
                            if self.osd_state.current_subtitle_text != cue.text {
                                self.osd_state.current_subtitle_text = cue.text.clone();
                            }
                        } else if !self.osd_state.current_subtitle_text.is_empty() {
                            self.osd_state.current_subtitle_text.clear();
                        }
                    }

                    // Continuous Autoplay / Queue Advance on Video Completion
                    // Strict guards prevent false triggers during initial loading, seek transitions, or stale timestamps
                    let is_eos = player.is_eos();
                    let played_long_enough = self
                        .video_started_at
                        .map(|t| t.elapsed() >= Duration::from_secs(5))
                        .unwrap_or(false);

                    if is_eos && self.pip_window_id.is_some() {
                        player.reset_eos();
                        player.pause();
                        self.osd_state.is_playing = false;
                    }

                    if self.autoplay_next
                        && self.pip_window_id.is_none()
                        && active_matches_playing
                        && played_long_enough
                        && self.osd_state.first_frame_rendered
                        && pos_ms > 3000
                        && dur_ms > 5000
                        && (is_eos || (dur_ms > 10_000 && pos_ms + 400 >= dur_ms && pos_ms <= dur_ms + 3000 && seek_unsuppressed && !player.is_buffering()))
                    {
                        player.reset_eos();
                        self.osd_state.first_frame_rendered = false;
                        self.finish_active_watch_session();

                        // Reset saved position of the completed video so reopening it starts from 00:00
                        if let Some(finished_vid) = self.playing_video_id.clone() {
                            self.config.saved_positions.remove(&finished_vid);
                            for t in &mut self.tabs {
                                if t.video_id == finished_vid {
                                    t.saved_pos_ms = 0;
                                }
                            }
                            if !self.recently_autoplayed.contains(&finished_vid) {
                                self.recently_autoplayed.push(finished_vid);
                                if self.recently_autoplayed.len() > 20 {
                                    self.recently_autoplayed.remove(0);
                                }
                            }
                        }

                        if !self.playback_queue.is_empty() {
                            let next_vid = self.playback_queue.remove(0);
                            return self.update(Message::OpenVideo(next_vid.video_id));
                        } else if let Some(details) = &self.watch_details {
                            if let Some(next_rec) = details
                                .recommended_videos
                                .iter()
                                .find(|r| r.video_id != details.video_id && !self.recently_autoplayed.contains(&r.video_id))
                                .or_else(|| details.recommended_videos.iter().find(|r| r.video_id != details.video_id))
                            {
                                let next_id = next_rec.video_id.clone();
                                return self.update(Message::OpenVideo(next_id));
                            }
                        }
                    }
                }

                if let Some(details) = &self.watch_details {
                    if details.is_live || details.live_chat_continuation.is_some() {
                        self.live_chat_poll_tick = self.live_chat_poll_tick.wrapping_add(1);
                        // Throttle live chat snapshot reads to ~1.5s intervals instead of every 100ms
                        if self.live_chat_poll_tick % 6 == 0 {
                            let chat_mgr = self.live_chat.clone();
                            return Task::perform(
                                async move { chat_mgr.get_messages().await },
                                Message::ChatMessagesBatch,
                            );
                        }
                    }
                }
                let base_task = self.update_fullscreen_cursor_visibility();
                if self.tabs_scroll_reset_pending {
                    self.tabs_scroll_reset_pending = false;
                    Task::batch([
                        base_task,
                        hover_preview_task,
                        iced::widget::scrollable::scroll_to(
                            iced::widget::scrollable::Id::new("tabs_scrollable"),
                            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                        ),
                    ])
                } else {
                    Task::batch([base_task, hover_preview_task])
                }
            }

            Message::ChatMessagesBatch(msgs) => {
                self.live_messages = msgs;
                Task::none()
            }

            Message::PowerChanged(profile) => {
                self.power_profile = profile;
                if let Some(player) = &self.player {
                    player.set_power_profile(profile);
                }
                Task::none()
            }

            Message::WatchDetailsLoadedPassive(res) => {
                if let Ok(details) = res {
                    crate::cache_manager::save_video_title(&details.video_id, &details.title);
                    if let Some(state) = self.buffer_downloads.get_mut(&details.video_id) {
                        state.title = details.title.clone();
                    }
                    self.tab_details_cache.insert(details.video_id.clone(), Arc::clone(&details));
                    if matches!(self.current_view, ViewMode::Watch(ref v) if v == &details.video_id) {
                        self.description_content = iced::widget::text_editor::Content::with_text(&details.description);

                        if let Some(idx) = self.active_tab_idx {
                            if idx < self.tabs.len() && self.tabs[idx].video_id == details.video_id {
                                if self.tabs[idx].title.is_empty() || self.tabs[idx].title == "Video" {
                                    self.tabs[idx].title = details.title.clone();
                                }
                                if self.tabs[idx].channel_name.is_empty() {
                                    self.tabs[idx].channel_name = details.channel_name.clone();
                                }
                            }
                        }

                        let mut rec_tasks = Vec::new();
                        for rec in &details.recommended_videos {
                            if let Some(task) = self.queue_thumbnail_download(&rec.thumbnail_url) {
                                rec_tasks.push(task);
                            }
                        }

                        if self.pip_window_id.is_some() && self.playing_video_id.as_deref() == Some(&details.video_id) {
                            self.pip_watch_details = Some(Arc::clone(&details));
                        }

                        if details.video_streams.is_empty() {
                            self.osd_state.has_playback_error = true;
                        }
                        self.watch_details = Some(details);
                        if !rec_tasks.is_empty() {
                            return Task::batch(rec_tasks);
                        }
                    }
                }
                Task::none()
            }

            Message::OpenVideo(video_id) => {
                self.hovered_card_id = None;
                self.hover_started_at = None;
                self.stop_hover_preview();
                crate::diagnostics::session_start(&video_id);
                if self.pip_window_id.is_some() {
                    trigger_save_kwin_pip_position();
                }
                // Save previous video's playback position and frame snapshot BEFORE mutating tab state or stopping player!
                self.snapshot_current_playing_frame();
                if let (Some(cur_idx), Some(player)) = (self.active_tab_idx, &self.player) {
                    if cur_idx < self.tabs.len()
                        && player.is_first_frame_rendered()
                        && self.playing_video_id.as_deref() == Some(self.tabs[cur_idx].video_id.as_str())
                    {
                        let pos = player.get_position_ms();
                        let dur = player.get_duration_ms();
                        if pos > 1000 && (dur == 0 || pos + 5000 < dur) {
                            self.tabs[cur_idx].saved_pos_ms = pos;
                            self.config
                                .saved_positions
                                .insert(self.tabs[cur_idx].video_id.clone(), pos);
                        }
                    }
                }

                // Stop the player and live chat FIRST so state is immediately reset
                if let Some(player) = &self.player {
                    if self.pip_window_id.is_some() {
                        player.shutdown_sync();
                    } else {
                        player.stop();
                    }
                }
                self.live_chat.stop();
                self.live_messages.clear();
                self.playing_video_id = None;
                self.video_started_at = None;
                self.playback_retry_count = 0;
                self.last_progress_pos_sec = 0;
                self.playing_from_local = false;
                self.progressive_playing_id = None;
                self.pending_progressive_playback = None;
                set_active_download_video(Some(&video_id));

                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Watch(video_id.clone());
                self.trigger_blur_loading();
                self.show_suggestions = false;
                self.watch_scroll_y = 0.0;
                self.active_subtitles.clear();
                self.osd_state.current_subtitle_text.clear();
                self.osd_state.selected_caption_lang = None;

                // Look up clicked VideoCard to pre-populate WatchDetails on frame 0 (0ms layout transition)
                let matched_card = self
                    .home_videos
                    .iter()
                    .find(|v| v.video_id == video_id)
                    .or_else(|| {
                        self.cached_home_feed
                            .iter()
                            .find(|v| v.video_id == video_id)
                    })
                    .or_else(|| {
                        self.watch_details
                            .as_ref()
                            .and_then(|d| d.recommended_videos.iter().find(|v| v.video_id == video_id))
                    })
                    .or_else(|| {
                        self.channel_details.as_ref().and_then(|ch| {
                            ch.tabs
                                .iter()
                                .flat_map(|t| t.videos.iter())
                                .find(|v| v.video_id == video_id)
                        })
                    })
                    .cloned();

                let mut existing_recs = self
                    .watch_details
                    .as_ref()
                    .map(|d| d.recommended_videos.clone())
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| self.home_videos.iter().take(10).cloned().collect());
                existing_recs.retain(|v| v.video_id != video_id);

                let existing_tab = self.tabs.iter().find(|t| t.video_id == video_id).cloned();

                self.watch_details = Some(Arc::new(WatchDetails {
                    video_id: video_id.clone(),
                    title: matched_card
                        .as_ref()
                        .map(|c| c.title.clone())
                        .or_else(|| existing_tab.as_ref().map(|t| t.title.clone()))
                        .unwrap_or_default(),
                    channel_name: matched_card
                        .as_ref()
                        .map(|c| c.channel_name.clone())
                        .or_else(|| existing_tab.as_ref().map(|t| t.channel_name.clone()))
                        .unwrap_or_default(),
                    channel_id: matched_card.as_ref().map(|c| c.channel_id.clone()).unwrap_or_default(),
                    channel_avatar: matched_card.as_ref().map(|c| c.channel_avatar.clone()).unwrap_or_default(),
                    subscriber_count: String::new(),
                    likes_str: String::new(),
                    dislikes_str: String::new(),
                    description: String::new(),
                    published_date: String::new(),
                    views_str: String::new(),
                    is_live: matched_card.as_ref().map(|c| c.is_live).unwrap_or(false),
                    is_subscribed: false,
                    like_status: "INDIFFERENT".to_string(),
                    live_chat_continuation: None,
                    recommended_videos: existing_recs,
                    comments: Vec::new(),
                comments_continuation: None,
                    video_streams: Vec::new(),
                    audio_streams: Vec::new(),
                    caption_tracks: Vec::new(),
                    chapters: Vec::new(),
                    parsed_desc_urls: Vec::new(),
                    parsed_desc_timestamps: Vec::new(),
                    videostats_playback_url: None,
                    is_members_only: matched_card.as_ref().map(|c| c.is_members_only).unwrap_or(false),
                    playability_error: None,
                }));

                let mut target_saved_pos_ms = self.config.saved_positions.get(&video_id).copied().unwrap_or(0);
                // Validate saved position against known card duration if available
                if let Some(card) = &matched_card {
                    if let Some(dur_secs) = innertube::InnerTubeClient::parse_timestamp_secs(&card.duration_str) {
                        let card_dur_ms = dur_secs * 1000;
                        if card_dur_ms > 5000 && target_saved_pos_ms + 5000 >= card_dur_ms {
                            target_saved_pos_ms = 0;
                            self.config.saved_positions.remove(&video_id);
                        }
                    }
                }

                if let Some(tab_idx) = self.tabs.iter().position(|t| t.video_id == video_id) {
                    self.active_tab_idx = Some(tab_idx);
                    if let Some(card) = &matched_card {
                        if let Some(dur_secs) = innertube::InnerTubeClient::parse_timestamp_secs(&card.duration_str) {
                            let card_dur_ms = dur_secs * 1000;
                            if card_dur_ms > 5000 && self.tabs[tab_idx].saved_pos_ms + 5000 >= card_dur_ms {
                                self.tabs[tab_idx].saved_pos_ms = 0;
                            }
                        }
                    }
                    if self.tabs[tab_idx].saved_pos_ms > 0 {
                        target_saved_pos_ms = self.tabs[tab_idx].saved_pos_ms;
                    } else if target_saved_pos_ms > 0 {
                        self.tabs[tab_idx].saved_pos_ms = target_saved_pos_ms;
                    }
                } else if let Some(cur_idx) = self.active_tab_idx {
                    if cur_idx < self.tabs.len() {
                        self.tabs[cur_idx].video_id = video_id.clone();
                        self.tabs[cur_idx].title = matched_card.as_ref().map(|c| c.title.clone()).unwrap_or_else(|| "Cargando...".to_string());
                        self.tabs[cur_idx].channel_name = matched_card.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default();
                        self.tabs[cur_idx].saved_pos_ms = target_saved_pos_ms;
                        if let Some(c) = &matched_card {
                            self.tabs[cur_idx].thumbnail_url = c.thumbnail_url.clone();
                        }
                    }
                } else {
                    self.tabs.push(ui::VideoTab {
                        video_id: video_id.clone(),
                        title: matched_card.as_ref().map(|c| c.title.clone()).unwrap_or_else(|| "Cargando...".to_string()),
                        channel_name: matched_card.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(),
                        saved_pos_ms: target_saved_pos_ms,
                        thumbnail_url: matched_card.as_ref().map(|c| c.thumbnail_url.clone()).unwrap_or_default(),
                    });
                    self.active_tab_idx = Some(self.tabs.len() - 1);
                }
                self.save_session();

                self.osd_state.current_pos_secs = target_saved_pos_ms / 1000;
                self.osd_state.buffered_pos_secs = target_saved_pos_ms / 1000;
                self.osd_state.duration_secs = matched_card
                    .as_ref()
                    .and_then(|c| innertube::InnerTubeClient::parse_timestamp_secs(&c.duration_str))
                    .unwrap_or(0);
                self.osd_state.first_frame_rendered = false;
                self.osd_state.is_buffering = false;
                self.osd_state.buffering_percent = 100;
                self.osd_state.is_playing = true;
                self.osd_state.show_speed_menu = false;
                self.osd_state.show_qualities = false;
                self.osd_state.show_audio_menu = false;
                self.osd_state.show_subtitles_menu = false;
                self.osd_state.on_mouse_move();

                self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(2000));
                self.sync_player_viewport();
                power_manager::trim_process_memory();

                // Check if video is already downloaded locally (shared helper also
                // refreshes buffer state for restored sessions / tab switches).
                if let Some((v_file, a_file)) = self.sync_local_cache_state(&video_id) {
                    self.osd_state.is_fully_buffered = true;
                    self.playing_from_local = true;
                    let v_str = format!("file://{}", v_file.to_string_lossy());
                    let a_str = a_file.as_ref().map(|p| format!("file://{}", p.to_string_lossy()));
                    let seek_ms = if target_saved_pos_ms > 0 { Some(target_saved_pos_ms) } else { None };
                    // A cached video plays straight from disk without waiting for YouTube metadata.
                    self.start_stream_playback(
                        &video_id,
                        &v_str,
                        a_str.as_deref(),
                        seek_ms,
                        true,
                        PlaybackSource::LocalFile,
                    );
                } else {
                    self.osd_state.is_fully_buffered = false;
                    self.playing_from_local = false;
                }

                self.current_request_id = self.current_request_id.wrapping_add(1);
                let req_id = self.current_request_id;

                let it = self.innertube.clone();
                let vid_for_task = video_id.clone();
                let watch_task = Task::perform(
                    async move { it.get_watch_details(&vid_for_task).await.map_err(|e| e.to_string()) },
                    move |res| Message::WatchDetailsLoaded(req_id, res),
                );

                let mut tasks = vec![watch_task, self.reset_watch_scroll_task()];
                if let Some(pip_id) = self.pip_window_id.take() {
                    let closing_pip_surf = std::mem::replace(&mut self.pip_surface_handle, 0);
                    self.pip_watch_details = None;
                    let (_main_disp, main_surf) = self.main_window_handles;
                    self.sync_player_viewport();
                    if let Some(player) = &self.player {
                        player.detach_surface_sync(closing_pip_surf, main_surf);
                    }
                    tasks.push(window::close(pip_id));
                }
                let poster_url = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", &video_id);
                if let Some(poster_task) = self.queue_thumbnail_download(&poster_url) {
                    tasks.push(poster_task);
                }
                if let Some(blur_task) = self.queue_blurred_poster(&video_id) {
                    tasks.push(blur_task);
                }
                Task::batch(tasks)
            }

            Message::WatchDetailsLoaded(req_id, res) => {
                if req_id != self.current_request_id {
                    return Task::none();
                }
                self.trigger_unblur_transition();
                match res {
                    Ok(mut details) => {
                        crate::diagnostics::session_details_loaded();

                        // Reset any active watch session before starting a new one
                        self.finish_active_watch_session();

                        // Preserve pre-populated title/channel_name if API fallback was generic
                        if let Some(prev) = &self.watch_details {
                            if prev.video_id == details.video_id {
                                if (details.title.is_empty() || details.title == "Sin título") && !prev.title.is_empty() {
                                    Arc::make_mut(&mut details).title = prev.title.clone();
                                }
                                if (details.channel_name.is_empty() || details.channel_name == "Canal de YouTube")
                                    && !prev.channel_name.is_empty()
                                {
                                    Arc::make_mut(&mut details).channel_name = prev.channel_name.clone();
                                }
                                if details.channel_id.is_empty() && !prev.channel_id.is_empty() {
                                    Arc::make_mut(&mut details).channel_id = prev.channel_id.clone();
                                }
                            }
                        }

                        crate::cache_manager::save_video_title(&details.video_id, &details.title);
                        if let Some(state) = self.buffer_downloads.get_mut(&details.video_id) {
                            state.title = details.title.clone();
                        }
                        self.watch_details = Some(Arc::clone(&details));
                        crate::cache_manager::save_video_title(&details.video_id, &details.title);
                    if let Some(state) = self.buffer_downloads.get_mut(&details.video_id) {
                        state.title = details.title.clone();
                    }
                    self.tab_details_cache.insert(details.video_id.clone(), Arc::clone(&details));
                        if self.tab_details_cache.len() > self.tabs.len() + 2 {
                            let open_vids: std::collections::HashSet<&str> =
                                self.tabs.iter().map(|t| t.video_id.as_str()).collect();
                            let cur_vid = details.video_id.as_str();
                            let play_vid = self.playing_video_id.as_deref();
                            self.tab_details_cache.retain(|k, _| {
                                k.as_str() == cur_vid || play_vid == Some(k.as_str()) || open_vids.contains(k.as_str())
                            });
                        }
                        if self.pip_window_id.is_some() && self.playing_video_id.as_deref() == Some(&details.video_id) {
                            self.pip_watch_details = Some(Arc::clone(&details));
                        }

                        let best_stream = select_best_stream(&details.video_streams, &self.config);
                        let approx_dur_ms = best_stream.map(|s| s.approx_duration_ms).unwrap_or(0);
                        if approx_dur_ms > 0 {
                            self.osd_state.duration_secs = approx_dur_ms / 1000;
                        }

                        // Sanitize any stale or finished saved_pos_ms against the actual stream duration
                        let mut initial_seek_ms: Option<u64> = None;
                        if let Some(tab_idx) = self.tabs.iter().position(|t| t.video_id == details.video_id) {
                            self.tabs[tab_idx].title = details.title.clone();
                            self.tabs[tab_idx].channel_name = details.channel_name.clone();
                            let saved_ms = self.tabs[tab_idx].saved_pos_ms;
                            if saved_ms > 0 {
                                if approx_dur_ms > 5000 && saved_ms + 5000 >= approx_dur_ms {
                                    // Stale / near-end timestamp: reset to 0 so video starts cleanly from the beginning
                                    self.tabs[tab_idx].saved_pos_ms = 0;
                                    self.config.saved_positions.remove(&details.video_id);
                                    self.osd_state.current_pos_secs = 0;
                                    self.osd_state.buffered_pos_secs = 0;
                                } else {
                                    initial_seek_ms = Some(saved_ms);
                                }
                            }
                            self.save_session();
                        }

                        // Record in local history immediately so History tab reflects the video right away
                        let dur_str = if self.osd_state.duration_secs > 0 {
                            ui::osd_controls::format_duration(self.osd_state.duration_secs)
                        } else {
                            "00:00".to_string()
                        };
                        self.config.record_playback_progress(
                            &details.video_id,
                            &details.title,
                            &details.channel_name,
                            &details.channel_id,
                            &details.channel_avatar,
                            &dur_str,
                            initial_seek_ms.unwrap_or(0),
                        );

                        self.osd_state.is_live = details.is_live;
                        if details.is_live {
                            self.osd_state.duration_secs = 0;
                        }

                        if details.is_live || details.live_chat_continuation.is_some() {
                            let chat = self.live_chat.clone();
                            let cont = details.live_chat_continuation.clone();
                            tokio::spawn(async move {
                                chat.set_continuation(cont).await;
                                chat.start_polling();
                            });
                        }

                        if let Some(stream) = best_stream {
                            let codec_tag = if stream.codecs.starts_with("av01") {
                                "AV1"
                            } else if stream.codecs.starts_with("vp9") || stream.codecs.starts_with("vp09") {
                                "VP9"
                            } else {
                                "H264"
                            };
                            self.osd_state.selected_quality_itag = stream.itag;
                            self.osd_state.selected_quality_label = format!("{} ({})", stream.quality_label, codec_tag);
                        }

                        if let Some(first_audio) = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang) {
                            self.osd_state.selected_audio_itag = first_audio.itag;
                            self.osd_state.selected_audio_track_id = first_audio.audio_track_id.clone();
                            self.osd_state.selected_audio_label = first_audio.audio_track_name.clone();
                        }

                        let desc_text = if self.description_expanded || details.description.chars().count() <= 240 {
                            details.description.clone()
                        } else {
                            let truncated: String = details.description.chars().take(240).collect();
                            format!("{truncated}...")
                        };
                        self.description_content = iced::widget::text_editor::Content::with_text(&desc_text);

                        let is_still_active_tab = self
                            .active_tab_idx
                            .and_then(|i| self.tabs.get(i))
                            .map(|t| t.video_id == details.video_id)
                            .unwrap_or(true);
                        let another_video_already_playing = self
                            .playing_video_id
                            .as_ref()
                            .map(|pid| pid != &details.video_id)
                            .unwrap_or(false)
                            && self.player.as_ref().map(|p| p.is_playing()).unwrap_or(false);

                        if is_still_active_tab && !another_video_already_playing {
                            let vid_for_play = details.video_id.clone();
                            let already_local_playback = self.playing_video_id.as_deref() == Some(vid_for_play.as_str())
                                && (self.playing_from_local
                                    || self.progressive_playing_id.as_deref() == Some(vid_for_play.as_str()));
                            if already_local_playback {
                                // Startup already launched this cached/progressive stream; keep it intact.
                                if let Some(player) = &self.player {
                                    let stream_height = best_stream.map(|s| s.height).unwrap_or(1080);
                                    player.set_stream_buffer_profile(stream_height, self.power_profile);
                                }
                                set_active_download_video(Some(&vid_for_play));
                            } else {
                                let stream_height = best_stream.map(|s| s.height).unwrap_or(1080);
                                if let Some(player) = &self.player {
                                    player.set_stream_buffer_profile(stream_height, self.power_profile);
                                }
                                let suppress_autoplay = self.suppress_autoplay_on_launch;
                                let auto_play = !suppress_autoplay;
                                let local_paths = self.sync_local_cache_state(&vid_for_play);
                                let progressive_ready = self.progressive_streams.get(&vid_for_play).cloned();
                                let download_in_progress = self
                                    .buffer_downloads
                                    .get(&vid_for_play)
                                    .map(|s| s.percent > 0 && !s.is_complete)
                                    .unwrap_or(false);
                                let remote_v = best_stream.map(|s| s.playback_uri("v")).unwrap_or_default();
                                let remote_a = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang)
                                    .map(|s| s.playback_uri("a"));

                                if let Some((v_file, a_file)) = local_paths {
                                    self.suppress_autoplay_on_launch = false;
                                    self.pending_progressive_playback = None;
                                    let v_str = format!("file://{}", v_file.to_string_lossy());
                                    let a_str = a_file.as_ref().map(|p| format!("file://{}", p.to_string_lossy()));
                                    self.start_stream_playback(
                                        &vid_for_play,
                                        &v_str,
                                        a_str.as_deref(),
                                        initial_seek_ms,
                                        auto_play,
                                        PlaybackSource::LocalFile,
                                    );
                                } else if let Some((v_url, a_url)) = progressive_ready {
                                    self.suppress_autoplay_on_launch = false;
                                    self.pending_progressive_playback = None;
                                    self.start_stream_playback(
                                        &vid_for_play,
                                        &v_url,
                                        a_url.as_deref(),
                                        initial_seek_ms,
                                        auto_play,
                                        PlaybackSource::Progressive,
                                    );
                                } else if details.is_live {
                                    if !remote_v.is_empty() {
                                        crate::diagnostics::log_event("STREAM", &format!("Launching playback for: {}", vid_for_play));
                                        self.suppress_autoplay_on_launch = false;
                                        self.start_stream_playback(
                                            &vid_for_play,
                                            &remote_v,
                                            remote_a.as_deref(),
                                            initial_seek_ms,
                                            auto_play,
                                            PlaybackSource::Remote,
                                        );
                                    } else {
                                        self.osd_state.has_playback_error = true;
                                    }
                                } else if self.config.full_buffer_tabs || download_in_progress {
                                    // Defer web playback: the progressive download provides
                                    // the local stream mpv will play (single network fetch).
                                    self.suppress_autoplay_on_launch = false;
                                    self.pending_progressive_playback = Some(PendingProgressivePlayback {
                                        video_id: vid_for_play.clone(),
                                        seek_ms: initial_seek_ms,
                                        auto_play,
                                    });
                                    self.osd_state.has_playback_error = false;
                                    self.osd_state.is_playing = auto_play;
                                    self.playing_video_id = Some(vid_for_play.clone());
                                    self.video_started_at = None;
                                    self.playback_retry_count = 0;
                                    self.playing_from_local = false;
                                    self.progressive_playing_id = None;
                                    self.osd_state.first_frame_rendered = false;
                                    self.osd_state.is_fully_buffered = false;
                                    self.osd_state.is_buffering = false;
                                    set_active_download_video(Some(&vid_for_play));
                                } else if !remote_v.is_empty() {
                                    crate::diagnostics::log_event("STREAM", &format!("Launching playback for: {}", vid_for_play));
                                    self.suppress_autoplay_on_launch = false;
                                    self.start_stream_playback(
                                        &vid_for_play,
                                        &remote_v,
                                        remote_a.as_deref(),
                                        initial_seek_ms,
                                        auto_play,
                                        PlaybackSource::Remote,
                                    );
                                } else {
                                    self.osd_state.has_playback_error = true;
                                }
                            }
                            self.sync_player_viewport();
                        }

                        // Trigger thumbnail downloads: prioritize channel avatar and top 4 recommendations immediately;
                        // delay subsequent off-screen thumbnails to prevent CPU & network starvation during video startup.
                        let mut tasks = Vec::new();
                        if self.config.subtitles_enabled && !details.caption_tracks.is_empty() {
                            let track_opt = if let Some(pref_lang) = &self.config.preferred_caption_lang {
                                details.caption_tracks.iter().find(|t| t.language_code == *pref_lang || t.language_code.starts_with(pref_lang))
                                    .or_else(|| details.caption_tracks.iter().find(|t| t.language_code.starts_with("es")))
                                    .or_else(|| details.caption_tracks.first())
                            } else {
                                details.caption_tracks.iter().find(|t| t.language_code.starts_with("es"))
                                    .or_else(|| details.caption_tracks.first())
                            };

                            if let Some(track) = track_opt {
                                self.osd_state.selected_caption_lang = Some(track.name.clone());
                                let base_url = track.base_url.clone();
                                let it = self.innertube.clone();
                                let vid = details.video_id.clone();
                                tasks.push(Task::perform(
                                    async move {
                                        let cues = it.fetch_captions(&base_url).await.map_err(|e| e.to_string());
                                        (vid, cues)
                                    },
                                    |(vid, res)| Message::CaptionsLoaded(vid, res),
                                ));
                            }
                        }
                        if self.config.full_buffer_tabs
                            && !details.is_live
                            && self.sync_local_cache_state(&details.video_id).is_none()
                        {
                            tasks.push(self.update(Message::TriggerFullBuffer(details.video_id.clone())));
                        }
                        if !details.channel_avatar.is_empty() {
                            if let Some(t) = self.queue_thumbnail_download(&details.channel_avatar) {
                                tasks.push(t);
                            }
                        }

                        // Metadata enrichment runs after playback has already
                        // been requested; it must never delay stream startup.
                        if let Some(token) = details.comments_continuation.clone() {
                            let it_comments = self.innertube.clone();
                            let comments_vid = details.video_id.clone();
                            let comments_request = req_id;
                            tasks.push(Task::perform(
                                async move {
                                    let res = it_comments
                                        .get_comments_by_continuation(&token)
                                        .await
                                        .map_err(|e| e.to_string());
                                    (comments_vid, res)
                                },
                                move |(vid, res)| Message::CommentsLoaded(comments_request, vid, res),
                            ));
                        }
                        {
                            let it_ryd = self.innertube.clone();
                            let ryd_vid = details.video_id.clone();
                            let ryd_vid_task = ryd_vid.clone();
                            tasks.push(Task::perform(
                                async move {
                                    let (dislikes, likes) = it_ryd.get_ryd_counts(&ryd_vid_task).await;
                                    (ryd_vid, dislikes, likes)
                                },
                                |(vid, dislikes, likes)| Message::RydCountsLoaded(vid, dislikes, likes),
                            ));
                        }
                        for (idx, video) in details.recommended_videos.iter().enumerate() {
                            let delay = if idx < 4 { 0 } else { 450 + (idx as u64) * 30 };
                            if let Some(t) = self.queue_thumbnail_download_delayed(&video.thumbnail_url, delay) {
                                tasks.push(t);
                            }
                            if !video.channel_avatar.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download_delayed(&video.channel_avatar, delay) {
                                    tasks.push(t);
                                }
                            }
                        }
                        for (idx, comment) in details.comments.iter().enumerate() {
                            let delay = 600 + (idx as u64) * 20;
                            if !comment.author_avatar.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download_delayed(&comment.author_avatar, delay) {
                                    tasks.push(t);
                                }
                            }
                        }

                        if !self.config.incognito_mode {
                            let it_sess = self.innertube.clone();
                            let v_sess = details.video_id.clone();
                            let dur_s = if approx_dur_ms > 0 {
                                (approx_dur_ms / 1000) as f64
                            } else {
                                self.osd_state.duration_secs as f64
                            };
                            tasks.push(Task::perform(
                                async move {
                                    it_sess.start_watch_session(&v_sess, dur_s).await.map(|(cpn, wt_url)| (v_sess, cpn, wt_url))
                                },
                                Message::WatchSessionStarted,
                            ));
                        }

                        if details.video_streams.is_empty() {
                            self.osd_state.has_playback_error = true;
                        }
                        self.watch_details = Some(details);
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(e) => {
                        eprintln!("[InnerTube] Error loading video watch details: {e}");
                        self.osd_state.has_playback_error = true;
                    }
                }
                Task::none()
            }

            Message::OpenChannel(channel_id) => {
                self.hovered_card_id = None;
                self.hover_started_at = None;
                self.stop_hover_preview();
                if channel_id.is_empty() {
                    return Task::none();
                }
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Channel(channel_id.clone());
                self.trigger_blur_loading();
                self.selected_channel_tab = 0;
                self.show_suggestions = false;

                let known_name = self
                    .watch_details
                    .as_ref()
                    .filter(|d| d.channel_id == channel_id)
                    .map(|d| d.channel_name.clone())
                    .or_else(|| {
                        self.home_videos
                            .iter()
                            .find(|v| v.channel_id == channel_id)
                            .map(|v| v.channel_name.clone())
                    })
                    .unwrap_or_default();

                let known_subscribed = self
                    .watch_details
                    .as_ref()
                    .filter(|d| d.channel_id == channel_id)
                    .map(|d| d.is_subscribed)
                    .unwrap_or(false);

                self.channel_details = Some(ChannelDetails {
                    channel_id: channel_id.clone(),
                    title: known_name,
                    handle: String::new(),
                    subscriber_count: String::new(),
                    is_subscribed: known_subscribed,
                    banner_url: None,
                    avatar_url: String::new(),
                    tabs: Vec::new(),
                });

                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.sync_player_viewport();
                power_manager::trim_process_memory();

                let scroll_top = iced::widget::scrollable::scroll_to(
                    iced::widget::scrollable::Id::new("channel_scrollable"),
                    iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
                let it = self.innertube.clone();
                let ch_task = Task::perform(
                    async move { it.get_channel(&channel_id).await.map_err(|e| e.to_string()) },
                    Message::ChannelLoaded,
                );
                Task::batch([ch_task, scroll_top])
            }

            Message::ChannelLoaded(res) => {
                self.trigger_unblur_transition();
                match res {
                    Ok(channel) => {
                        let mut tasks = Vec::new();
                        if !channel.avatar_url.is_empty() {
                            if let Some(t) = self.queue_thumbnail_download(&channel.avatar_url) {
                                tasks.push(t);
                            }
                        }
                        if let Some(banner) = &channel.banner_url {
                            if let Some(t) = self.queue_thumbnail_download(banner) {
                                tasks.push(t);
                            }
                        }
                        if let Some(tab) = channel.tabs.get(self.selected_channel_tab) {
                            for v in &tab.videos {
                                if let Some(t) = self.queue_thumbnail_download(&v.thumbnail_url) {
                                    tasks.push(t);
                                }
                                if !v.channel_avatar.is_empty() {
                                    if let Some(t) = self.queue_thumbnail_download(&v.channel_avatar) {
                                        tasks.push(t);
                                    }
                                }
                            }
                        }
                        self.channel_details = Some(channel);
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(e) => eprintln!("[InnerTube] Error loading channel: {e}"),
                }
                Task::none()
            }

            Message::SelectChannelTab(idx) => {
                self.selected_channel_tab = idx;
                self.trigger_unblur_transition();
                let mut tasks = Vec::new();
                if let Some(channel) = &self.channel_details {
                    if let Some(tab) = channel.tabs.get(idx) {
                        let urls: Vec<(String, String)> = tab
                            .videos
                            .iter()
                            .map(|v| (v.thumbnail_url.clone(), v.channel_avatar.clone()))
                            .collect();
                        for (t_url, a_url) in urls {
                            if let Some(t) = self.queue_thumbnail_download(&t_url) {
                                tasks.push(t);
                            }
                            if !a_url.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download(&a_url) {
                                    tasks.push(t);
                                }
                            }
                        }
                    }
                }
                if !tasks.is_empty() {
                    return Task::batch(tasks);
                }
                Task::none()
            }

            Message::GoHome => {
                self.hovered_card_id = None;
                self.hover_started_at = None;
                self.stop_hover_preview();
                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Home;
                self.active_tab_idx = None;
                self.show_suggestions = false;
                self.show_auth_modal = false;

                self.sync_player_viewport();
                power_manager::trim_process_memory();

                let scroll_top = self.reset_home_scroll_task();
                if !self.cached_home_feed.is_empty() {
                    self.home_videos = self.cached_home_feed.clone();
                    self.trigger_unblur_transition();
                    let urls: Vec<(String, String)> = self
                        .home_videos
                        .iter()
                        .map(|v| (v.thumbnail_url.clone(), v.channel_avatar.clone()))
                        .collect();
                    let mut tasks = vec![scroll_top];
                    for (t_url, a_url) in urls {
                        if let Some(t) = self.queue_thumbnail_download(&t_url) {
                            tasks.push(t);
                        }
                        if !a_url.is_empty() {
                            if let Some(t) = self.queue_thumbnail_download(&a_url) {
                                tasks.push(t);
                            }
                        }
                    }
                    return Task::batch(tasks);
                } else {
                    self.home_videos.clear();
                    self.trigger_blur_loading();
                    let it = self.innertube.clone();
                    let feed_task = Task::perform(
                        async move { it.get_home_feed().await.map_err(|e| e.to_string()) },
                        Message::HomeFeedLoaded,
                    );
                    return Task::batch([feed_task, scroll_top]);
                }
            }

            Message::GoBack => {
                let target = self.previous_view.clone();
                self.previous_view = ViewMode::Home;
                match target {
                    ViewMode::Home => self.update(Message::GoHome),
                    ViewMode::Subscriptions => self.update(Message::OpenSubscriptions),
                    ViewMode::Watch(v) => self.update(Message::OpenVideo(v)),
                    ViewMode::Channel(c) => self.update(Message::OpenChannel(c)),
                    ViewMode::VideoFullscreen => self.update(Message::ToggleFullscreen),
                    ViewMode::History => self.update(Message::OpenHistory),
                    ViewMode::Downloads => self.update(Message::OpenDownloads),
                    ViewMode::Playlists => self.update(Message::OpenPlaylists),
                }
            }

            Message::SearchInputChanged(query) => {
                if !self.search_input_focused {
                    self.search_input_focused = true;
                    self.search_hover_exit_at = None;
                    self.trigger_search_anim(300.0);
                }
                self.search_query = query.clone();
                self.search_request_id = self.search_request_id.wrapping_add(1);
                let req_id = self.search_request_id;

                if query.trim().len() >= 2 && self.current_search_bar_width() >= 250.0 {
                    self.show_suggestions = true;
                    let it = self.innertube.clone();
                    return Task::perform(
                        async move {
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                            (req_id, it.get_search_suggestions(&query).await)
                        },
                        |(id, suggs)| Message::SuggestionsLoaded(id, suggs),
                    );
                } else {
                    self.show_suggestions = false;
                    self.suggestions.clear();
                }
                Task::none()
            }

            Message::SuggestionsLoaded(req_id, suggs) => {
                if self.search_request_id == req_id {
                    self.suggestions = suggs;
                }
                Task::none()
            }

            Message::SelectSuggestion(query) => {
                if self.search_input_focused {
                    self.search_input_focused = false;
                    self.trigger_search_anim(if self.search_hovered { 300.0 } else { 145.0 });
                }
                self.search_query = query;
                self.show_suggestions = false;
                self.update(Message::SearchSubmitted)
            }

            Message::SearchSubmitted => {
                self.hovered_card_id = None;
                self.hover_started_at = None;
                self.stop_hover_preview();
                if self.search_input_focused {
                    self.search_input_focused = false;
                    self.trigger_search_anim(if self.search_hovered { 300.0 } else { 145.0 });
                }
                let query = self.search_query.trim().to_string();
                if query.is_empty() {
                    return Task::none();
                }
                self.show_suggestions = false;

                // Check if query is a direct YouTube link or video ID
                if let Some(vid) = extract_youtube_video_id(&query) {
                    if let Some(active_idx) = self.active_tab_idx {
                        if active_idx < self.tabs.len() && self.tabs[active_idx].video_id.is_empty() {
                            self.tabs[active_idx].video_id = vid.clone();
                            self.tabs[active_idx].title = "Cargando...".to_string();
                            self.save_session();
                        }
                    }
                    self.search_query.clear();
                    return self.update(Message::OpenVideo(vid));
                }

                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Home;
                self.trigger_blur_loading();
                self.sync_player_viewport();

                let scroll_top = self.reset_home_scroll_task();
                let it = self.innertube.clone();
                let search_task = Task::perform(
                    async move { it.search(&query).await.map_err(|e| e.to_string()) },
                    Message::SearchResultsLoaded,
                );
                Task::batch([search_task, scroll_top])
            }

            Message::SearchResultsLoaded(res) => {
                self.trigger_unblur_transition();
                match res {
                    Ok(videos) => {
                        let mut tasks = Vec::new();
                        for v in &videos {
                            if let Some(t) = self.queue_thumbnail_download(&v.thumbnail_url) {
                                tasks.push(t);
                            }
                            if !v.channel_avatar.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download(&v.channel_avatar) {
                                    tasks.push(t);
                                }
                            }
                        }
                        self.home_videos = videos;
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(e) => eprintln!("[InnerTube] Search error: {e}"),
                }
                Task::none()
            }

            Message::HomeFeedLoaded(res) => {
                self.trigger_unblur_transition();
                if let Ok(r) = self.auth_session.try_read() {
                    if r.is_authenticated() {
                        self.session_expired = false;
                        self.auth_status = "[OK] Sesion activa de YouTube".to_string();
                    }
                }
                match res {
                    Ok(videos) => {
                        let mut tasks = Vec::new();
                        for v in &videos {
                            if let Some(t) = self.queue_thumbnail_download(&v.thumbnail_url) {
                                tasks.push(t);
                            }
                            if !v.channel_avatar.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download(&v.channel_avatar) {
                                    tasks.push(t);
                                }
                            }
                        }
                        self.cached_home_feed = videos.clone();
                        if matches!(self.current_view, ViewMode::Home) {
                            self.home_videos = videos;
                            self.trigger_unblur_transition();
                        }
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(e) => {
                        eprintln!("[InnerTube] Error loading feed: {e} — retrying in 3s");
                        if self.home_videos.is_empty() {
                            let it = self.innertube.clone();
                            return Task::perform(
                                async move {
                                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                                    it.get_home_feed().await.map_err(|e| e.to_string())
                                },
                                Message::HomeFeedLoaded,
                            );
                        }
                    }
                }
                Task::none()
            }

            Message::ThumbnailDownloaded(url, handle, blurred_opt, tint_opt) => {
                self.in_flight_thumbnails.remove(&url);
                // Deduplicate LRU queue so the same URL never appears twice
                self.thumbnail_order.retain(|k| k != &url);

                // Each video card uses 2 slots (1 thumbnail + 1 avatar) and Watch view uses ~82 slots.
                // Setting 220 (Battery) / 320 (AC) holds ~110-160 cards + avatars without evicting visible items
                // or thrashing iced_wgpu texture atlas Handle IDs.
                let limit = if self.power_profile == PowerProfile::Battery { 220 } else { 320 };
                let mut evicted = false;

                // Collect protected URLs (current watch recommendations + channel avatar + open tabs)
                let mut protected_urls = std::collections::HashSet::new();
                for tab in &self.tabs {
                    if !tab.thumbnail_url.is_empty() {
                        protected_urls.insert(tab.thumbnail_url.as_str());
                    }
                }
                if let Some(details) = &self.watch_details {
                    if !details.channel_avatar.is_empty() {
                        protected_urls.insert(details.channel_avatar.as_str());
                    }
                    for rec in &details.recommended_videos {
                        if !rec.thumbnail_url.is_empty() {
                            protected_urls.insert(rec.thumbnail_url.as_str());
                        }
                    }
                }

                let mut attempts = 0;
                let max_attempts = self.thumbnail_order.len();
                while self.thumbnail_cache.len() >= limit && attempts < max_attempts {
                    attempts += 1;
                    if let Some(first_key) = self.thumbnail_order.pop_front() {
                        if protected_urls.contains(first_key.as_str()) && self.thumbnail_order.len() > protected_urls.len() {
                            // Cycle protected URL to the back of the queue so it survives LRU eviction
                            self.thumbnail_order.push_back(first_key);
                        } else {
                            self.thumbnail_cache.remove(&first_key);
                            self.blurred_thumbnails.remove(&first_key);
                            self.card_tints.remove(&first_key);
                            evicted = true;
                        }
                    } else {
                        break;
                    }
                }
                if evicted && self.last_memory_trim.elapsed().as_secs() >= 5 {
                    self.last_memory_trim = std::time::Instant::now();
                    crate::power_manager::trim_process_memory();
                }

                if let Some(blurred) = blurred_opt {
                    self.blurred_thumbnails.insert(url.clone(), blurred);
                }
                if let Some(tint) = tint_opt {
                    self.card_tints.insert(url.clone(), tint);
                }
                self.thumbnail_cache.insert(url.clone(), handle);
                self.thumbnail_order.push_back(url);
                Task::none()
            }

            Message::BlurredPosterReady(video_id, handle) => {
                if !video_id.is_empty() {
                    if self.blurred_posters.len() > 20 {
                        self.blurred_posters.clear();
                    }
                    self.blurred_posters.insert(video_id, handle);
                }
                Task::none()
            }

            Message::ThumbnailFailed(url) => {
                self.in_flight_thumbnails.remove(&url);
                Task::none()
            }

            Message::WatchScrolled(viewport) => {
                self.watch_scroll_y = viewport.absolute_offset().y;
                self.sync_player_viewport();
                if (self.watch_scroll_y - self.last_watch_thumb_check_y).abs() >= 180.0 {
                    self.last_watch_thumb_check_y = self.watch_scroll_y;
                    if let Some(details) = self.watch_details.clone() {
                        return self.ensure_watch_thumbnails_queued(&details);
                    }
                }
                Task::none()
            }

            Message::HomeScrolled(viewport) => {
                let rel_y = viewport.relative_offset().y;
                let mut tasks = Vec::new();

                // Re-queue any evicted thumbnails around the current scroll region so cards never stay blank
                let total = self.home_videos.len();
                if total > 0 {
                    let center_idx = ((rel_y.clamp(0.0, 1.0) * (total as f32)) as usize).min(total.saturating_sub(1));
                    let start_idx = center_idx.saturating_sub(18);
                    let end_idx = (center_idx + 24).min(total);
                    let slice_urls: Vec<(String, String)> = self.home_videos[start_idx..end_idx]
                        .iter()
                        .map(|v| (v.thumbnail_url.clone(), v.channel_avatar.clone()))
                        .collect();
                    for (t_url, a_url) in slice_urls {
                        if let Some(t) = self.queue_thumbnail_download(&t_url) {
                            tasks.push(t);
                        }
                        if !a_url.is_empty() {
                            if let Some(t) = self.queue_thumbnail_download(&a_url) {
                                tasks.push(t);
                            }
                        }
                    }
                }

                if rel_y > 0.72 && !self.is_loading_more_feed && !self.home_videos.is_empty() {
                    self.is_loading_more_feed = true;
                    let it = self.innertube.clone();
                    tasks.push(Task::perform(
                        async move { it.fetch_more_feed().await.map_err(|e| e.to_string()) },
                        Message::MoreFeedLoaded,
                    ));
                }
                if !tasks.is_empty() {
                    return Task::batch(tasks);
                }
                Task::none()
            }

            Message::MoreFeedLoaded(res) => {
                self.is_loading_more_feed = false;
                if let Ok(new_videos) = res {
                    if !new_videos.is_empty() {
                        let existing_ids: std::collections::HashSet<String> =
                            self.home_videos.iter().map(|v| v.video_id.clone()).collect();
                        let mut added = Vec::new();
                        for v in new_videos {
                            if !existing_ids.contains(&v.video_id) && !added.iter().any(|a: &VideoCard| a.video_id == v.video_id) {
                                added.push(v);
                            }
                        }
                        if !added.is_empty() {
                            let mut tasks = Vec::new();
                            for v in &added {
                                if let Some(t) = self.queue_thumbnail_download(&v.thumbnail_url) {
                                    tasks.push(t);
                                }
                                if !v.channel_avatar.is_empty() {
                                    if let Some(t) = self.queue_thumbnail_download(&v.channel_avatar) {
                                        tasks.push(t);
                                    }
                                }
                            }
                            self.home_videos.extend(added.clone());
                            if matches!(self.current_view, ViewMode::Home) && self.search_query.trim().is_empty() {
                                self.cached_home_feed.extend(added);
                            }
                            if !tasks.is_empty() {
                                return Task::batch(tasks);
                            }
                        }
                    }
                }
                Task::none()
            }

            Message::TabsScrolled(viewport) => {
                self.tabs_scroll_x = viewport.absolute_offset().x;
                self.tabs_viewport_width = viewport.bounds().width;
                let max_offset = (viewport.content_bounds().width - viewport.bounds().width).max(0.0);
                self.tabs_max_scroll_x = max_offset;
                Task::none()
            }

            Message::TabsFirstRowScrolled(viewport) => {
                // Measurement only: the first row never scrolls by itself.
                self.tabs_first_row_width = viewport.bounds().width;
                Task::none()
            }

            Message::VideoHitboxClicked => {
                if self.osd_state.close_all_menus() {
                    if self.is_fullscreen {
                        self.sync_player_viewport();
                    }
                    return Task::none();
                }
                let now = std::time::Instant::now();
                if let Some(prev) = self.osd_state.last_click_time {
                    if now.duration_since(prev).as_millis() < 320 {
                        self.osd_state.last_click_time = None;
                        // Revert the first click's play/pause toggle
                        let _ = self.update(Message::PlayPauseToggle);
                        return self.update(Message::ToggleFullscreen);
                    }
                }
                self.osd_state.last_click_time = Some(now);
                self.update(Message::PlayPauseToggle)
            }

            Message::CloseOsdMenus => {
                if self.osd_state.close_all_menus() && self.is_fullscreen {
                    self.sync_player_viewport();
                }
                Task::none()
            }

            Message::ToggleSaveDefaultQuality => {
                self.osd_state.set_as_default_quality = !self.osd_state.set_as_default_quality;
                self.osd_state.on_mouse_move();
                Task::none()
            }

            Message::StartPipDrag => {
                self.last_pip_resize_edge = None;
                let now = std::time::Instant::now();
                if let Some(prev) = self.osd_state.last_click_time {
                    if now.duration_since(prev).as_millis() < 350 {
                        self.osd_state.last_click_time = None;
                        return self.update(Message::RestoreFromPip);
                    }
                }
                self.osd_state.last_click_time = Some(now);
                if let Some(pip_id) = self.pip_window_id {
                    return window::drag(pip_id);
                }
                Task::none()
            }

            Message::StartPipEdgeResize(edge) => {
                // Native compositor-driven resize (xdg_toplevel.resize), like Firefox PiP.
                self.last_pip_resize_edge = Some(edge);
                if let Some(pip_id) = self.pip_window_id {
                    use iced::window::ResizeEdge as E;
                    let e = match edge {
                        PipResizeEdge::Right => E::East,
                        PipResizeEdge::Left => E::West,
                        PipResizeEdge::Top => E::North,
                        PipResizeEdge::Bottom => E::South,
                        PipResizeEdge::TopRight => E::NorthEast,
                        PipResizeEdge::TopLeft => E::NorthWest,
                        PipResizeEdge::BottomRight => E::SouthEast,
                        PipResizeEdge::BottomLeft => E::SouthWest,
                    };
                    return window::drag_resize(pip_id, e);
                }
                Task::none()
            }

            Message::PlayPauseToggle => {
                let pending_view_toggle = match &self.current_view {
                    ViewMode::Watch(v) => self
                        .pending_progressive_playback
                        .as_ref()
                        .map(|p| &p.video_id == v)
                        .unwrap_or(false),
                    _ => false,
                };
                if pending_view_toggle {
                    if let Some(pending) = self.pending_progressive_playback.as_mut() {
                        pending.auto_play = !pending.auto_play;
                        let is_play = pending.auto_play;
                        self.osd_state.is_playing = is_play;
                        self.osd_state.play_pause_anim = Some((std::time::Instant::now(), is_play));
                        self.power_manager.set_screensaver_inhibit(is_play);
                    }
                    return Task::none();
                }
                if let ViewMode::Watch(ref view_vid) = self.current_view {
                    if self.playing_video_id.as_deref() != Some(view_vid.as_str())
                        && (self.pip_window_id.is_none()
                            || (!self.pip_cursor_hovered && self.focused_window != self.pip_window_id))
                    {
                        let vid = view_vid.clone();
                        let close_pip_task = if self.pip_window_id.is_some() {
                            self.update(Message::ClosePip)
                        } else {
                            Task::none()
                        };

                        let details_opt = self
                            .watch_details
                            .as_ref()
                            .filter(|d| &d.video_id == &vid && !d.video_streams.is_empty())
                            .cloned()
                            .or_else(|| {
                                self.tab_details_cache
                                    .get(&vid)
                                    .filter(|d| !d.video_streams.is_empty())
                                    .cloned()
                            });

                        if let (Some(details), Some(player)) = (details_opt, self.player.clone()) {
                            self.snapshot_current_playing_frame();
                            if let Some(prev_vid) = self.playing_video_id.clone() {
                                let pos = player.get_position_ms();
                                let dur = player.get_duration_ms();
                                if pos > 1000 && (dur == 0 || pos + 5000 < dur) {
                                    for tab in &mut self.tabs {
                                        if tab.video_id == prev_vid {
                                            tab.saved_pos_ms = pos;
                                        }
                                    }
                                    self.config.saved_positions.insert(prev_vid, pos);
                                }
                            }

                            if let Some(stream) = select_best_stream(&details.video_streams, &self.config) {
                                let stream_height = stream.height;
                                let local_paths = self.sync_local_cache_state(&vid);
                                let progressive_ready = self.progressive_streams.get(&vid).cloned();
                                let download_in_progress = self
                                    .buffer_downloads
                                    .get(&vid)
                                    .map(|s| s.percent > 0 && !s.is_complete)
                                    .unwrap_or(false);
                                let defer_progressive = local_paths.is_none()
                                    && progressive_ready.is_none()
                                    && !details.is_live
                                    && (download_in_progress || self.config.full_buffer_tabs);
                                let (v_uri, a_uri, source) = if let Some((v_file, a_file)) = local_paths {
                                    let v_str = format!("file://{}", v_file.to_string_lossy());
                                    let a_str = a_file
                                        .as_ref()
                                        .map(|p| format!("file://{}", p.to_string_lossy()));
                                    (v_str, a_str, Some(PlaybackSource::LocalFile))
                                } else if let Some((v_url, a_url)) = progressive_ready {
                                    (v_url, a_url, Some(PlaybackSource::Progressive))
                                } else if defer_progressive {
                                    (String::new(), None, None)
                                } else {
                                    let v = stream.playback_uri("v");
                                    let a = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang)
                                        .map(|s| s.playback_uri("a"));
                                    (v, a, Some(PlaybackSource::Remote))
                                };
                                let seek_target = self
                                    .tabs
                                    .iter()
                                    .find(|t| t.video_id == vid)
                                    .map(|t| t.saved_pos_ms)
                                    .filter(|&p| p > 0);

                                self.finish_active_watch_session();
                                let mut start_tasks = vec![close_pip_task];
                                if !self.config.incognito_mode {
                                    let it_sess = self.innertube.clone();
                                    let v_sess = details.video_id.clone();
                                    let dur_s = if stream.approx_duration_ms > 0 {
                                        (stream.approx_duration_ms / 1000) as f64
                                    } else {
                                        self.osd_state.duration_secs as f64
                                    };
                                    start_tasks.push(Task::perform(
                                        async move {
                                            it_sess.start_watch_session(&v_sess, dur_s).await.map(|(cpn, wt_url)| (v_sess, cpn, wt_url))
                                        },
                                        Message::WatchSessionStarted,
                                    ));
                                }

                                if details.video_streams.is_empty() {
                                    self.osd_state.has_playback_error = true;
                                }
                                self.watch_details = Some(details);
                                self.inactive_tab_osd_state.is_playing = true;
                                self.osd_state.play_pause_anim = Some((std::time::Instant::now(), true));
                                self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                                self.power_manager.set_screensaver_inhibit(true);
                                player.set_stream_buffer_profile(stream_height, self.power_profile);

                                if let Some(source) = source {
                                    let _ = self.start_stream_playback(
                                        &vid,
                                        &v_uri,
                                        a_uri.as_deref(),
                                        seek_target,
                                        true,
                                        source,
                                    );
                                } else {
                                    self.pending_progressive_playback = Some(PendingProgressivePlayback {
                                        video_id: vid.clone(),
                                        seek_ms: seek_target,
                                        auto_play: true,
                                    });
                                    self.playing_video_id = Some(vid.clone());
                                    self.video_started_at = None;
                                    self.playback_retry_count = 0;
                                    self.playing_from_local = false;
                                    self.progressive_playing_id = None;
                                    self.osd_state.is_playing = true;
                                    self.osd_state.first_frame_rendered = false;
                                    self.osd_state.has_playback_error = false;
                                    self.osd_state.is_fully_buffered = false;
                                    self.osd_state.is_buffering = false;
                                    set_active_download_video(Some(&vid));
                                    start_tasks.push(self.update(Message::TriggerFullBuffer(vid.clone())));
                                }
                                self.sync_player_viewport();
                                return Task::batch(start_tasks);
                            }
                        }

                        return Task::batch([close_pip_task, self.update(Message::OpenVideo(vid))]);
                    }
                }

                if let Some(player) = &self.player {
                    let is_play = player.toggle_playback();
                    self.osd_state.is_playing = is_play;
                    self.osd_state.play_pause_anim = Some((std::time::Instant::now(), is_play));
                    self.power_manager.set_screensaver_inhibit(is_play);
                    if !is_play && !self.config.incognito_mode {
                        if let Some(session) = &mut self.active_watch_session {
                            let it = self.innertube.clone();
                            let vid = session.video_id.clone();
                            let cpn = session.cpn.clone();
                            let wt_url = session.watchtime_url.clone();
                            let st = session.last_reported_secs;
                            let et = self.osd_state.current_pos_secs as f64;
                            let dur = session.duration_secs;
                            session.last_reported_secs = et;
                            session.last_heartbeat_instant = std::time::Instant::now();
                            tokio::spawn(async move {
                                it.report_watchtime_heartbeat(&vid, &cpn, &wt_url, st, et, dur, false).await;
                            });
                        }
                    }
                }
                Task::none()
            }

            Message::StopPlayback => {
                self.finish_active_watch_session();
                if let Some(player) = &self.player {
                    player.stop();
                }
                self.playing_video_id = None;
                self.video_started_at = None;
                self.playback_retry_count = 0;
                self.playing_from_local = false;
                self.progressive_playing_id = None;
                self.osd_state.is_playing = false;
                self.power_manager.set_screensaver_inhibit(false);
                crate::power_manager::purge_working_set_on_idle();
                Task::none()
            }

            Message::Seek(target_secs) => {
                crate::diagnostics::session_seek_start(self.osd_state.current_pos_secs * 1000, target_secs * 1000);
                self.osd_state.close_all_menus();
                let pending_seek = match &self.current_view {
                    ViewMode::Watch(v) => self
                        .pending_progressive_playback
                        .as_ref()
                        .map(|p| &p.video_id == v)
                        .unwrap_or(false),
                    _ => false,
                };
                if pending_seek {
                    if let Some(pending) = self.pending_progressive_playback.as_mut() {
                        pending.seek_ms = Some(target_secs * 1000);
                    }
                    self.osd_state.current_pos_secs = target_secs;
                    self.osd_state.buffered_pos_secs = target_secs;
                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                    return Task::none();
                }
                if let Some(player) = &self.player {
                    let target_ms = target_secs * 1000;
                    // Deferred hot-swap: if video finished downloading while playing from web, switch to local seamlessly on seek
                    if !player.is_playing_local() {
                        if let Some(vid) = &self.playing_video_id {
                            if let Some(buf_st) = self.buffer_downloads.get(vid) {
                                if buf_st.is_complete
                                    && buf_st.video_path.as_ref().is_some_and(|p| p.is_file())
                                {
                                    let v_p = buf_st.video_path.as_ref().unwrap();
                                    let v_str = format!("file://{}", v_p.to_string_lossy());
                                    let a_str = buf_st
                                        .audio_path
                                        .as_ref()
                                        .filter(|p| p.is_file())
                                        .map(|p| format!("file://{}", p.to_string_lossy()));
                                    let is_playing = self.osd_state.is_playing;
                                    self.playing_from_local = true;
                                    self.osd_state.is_fully_buffered = true;
                                    self.osd_state.is_buffering = false;
                                    if is_playing {
                                        let _ = player.play_stream_with_seek(&v_str, a_str.as_deref(), Some(target_ms));
                                    } else {
                                        let _ = player.play_stream_with_seek_paused(&v_str, a_str.as_deref(), Some(target_ms));
                                    }
                                    self.osd_state.current_pos_secs = target_secs;
                                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                                    return Task::none();
                                }
                            }
                        }
                    }

                    player.seek_ms(target_ms);
                    self.osd_state.current_pos_secs = target_secs;
                    if !player.is_playing_local() {
                        self.osd_state.is_buffering = true;
                    }
                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                }
                Task::none()
            }

            Message::SeekRelative(delta) => {
                let pending_seek = match &self.current_view {
                    ViewMode::Watch(v) => self
                        .pending_progressive_playback
                        .as_ref()
                        .map(|p| &p.video_id == v)
                        .unwrap_or(false),
                    _ => false,
                };
                if pending_seek {
                    let cur_ms = self
                        .pending_progressive_playback
                        .as_ref()
                        .and_then(|p| p.seek_ms)
                        .unwrap_or(self.osd_state.current_pos_secs * 1000);
                    let target_ms = if delta < 0 {
                        cur_ms.saturating_sub((-delta as u64) * 1000)
                    } else {
                        cur_ms.saturating_add((delta as u64) * 1000)
                    };
                    if let Some(pending) = self.pending_progressive_playback.as_mut() {
                        pending.seek_ms = Some(target_ms);
                    }
                    self.osd_state.current_pos_secs = target_ms / 1000;
                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                    self.osd_state.trigger_seek_feedback(delta);
                    return Task::none();
                }
                if let Some(player) = &self.player {
                    let cur_ms = player.get_position_ms();
                    let target_ms = if delta < 0 {
                        cur_ms.saturating_sub((-delta as u64) * 1000)
                    } else {
                        cur_ms.saturating_add((delta as u64) * 1000)
                    };

                    // Deferred hot-swap: if video finished downloading while playing from web, switch to local seamlessly on relative seek
                    if !player.is_playing_local() {
                        if let Some(vid) = &self.playing_video_id {
                            if let Some(buf_st) = self.buffer_downloads.get(vid) {
                                if buf_st.is_complete
                                    && buf_st.video_path.as_ref().is_some_and(|p| p.is_file())
                                {
                                    let v_p = buf_st.video_path.as_ref().unwrap();
                                    let v_str = format!("file://{}", v_p.to_string_lossy());
                                    let a_str = buf_st
                                        .audio_path
                                        .as_ref()
                                        .filter(|p| p.is_file())
                                        .map(|p| format!("file://{}", p.to_string_lossy()));
                                    let is_playing = self.osd_state.is_playing;
                                    self.playing_from_local = true;
                                    self.osd_state.is_fully_buffered = true;
                                    self.osd_state.is_buffering = false;
                                    if is_playing {
                                        let _ = player.play_stream_with_seek(&v_str, a_str.as_deref(), Some(target_ms));
                                    } else {
                                        let _ = player.play_stream_with_seek_paused(&v_str, a_str.as_deref(), Some(target_ms));
                                    }
                                    self.osd_state.current_pos_secs = target_ms / 1000;
                                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                                    self.osd_state.trigger_seek_feedback(delta);
                                    return Task::none();
                                }
                            }
                        }
                    }

                    let actual_ms = player.seek_ms(target_ms);
                    self.osd_state.current_pos_secs = actual_ms / 1000;
                    if !player.is_playing_local() {
                        self.osd_state.is_buffering = true;
                    }
                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(800));
                    self.osd_state.trigger_seek_feedback(delta);
                }
                Task::none()
            }

            Message::VolumeChanged(vol) => {
                let clamped_vol = vol.clamp(0.0, 1.0);
                self.osd_state.volume = clamped_vol;
                self.config.saved_volume = Some(clamped_vol);
                self.config.is_muted = Some(clamped_vol <= 0.001);
                self.config.save_async();
                if let Some(player) = &self.player {
                    player.set_volume(clamped_vol as f64);
                }
                let pct = (clamped_vol * 100.0).round() as u32;
                let (icon, text) = if clamped_vol <= 0.001 {
                    (ToastIcon::VolumeMute, "Silenciado".to_string())
                } else if clamped_vol < 0.35 {
                    (ToastIcon::VolumeLow, format!("{pct}%"))
                } else {
                    (ToastIcon::VolumeHigh, format!("{pct}%"))
                };
                self.toast_state = Some(ToastState {
                    icon,
                    text,
                    created_at: std::time::Instant::now(),
                });
                Task::none()
            }

            Message::ToggleMute => {
                if self.osd_state.volume > 0.001 {
                    self.saved_volume = self.osd_state.volume;
                    self.update(Message::VolumeChanged(0.0))
                } else {
                    let restore = if self.saved_volume > 0.001 { self.saved_volume } else { 1.0 };
                    self.update(Message::VolumeChanged(restore))
                }
            }

            Message::ToggleQualityMenu => {
                self.osd_state.show_qualities = !self.osd_state.show_qualities;
                if self.osd_state.show_qualities {
                    self.osd_state.show_audio_menu = false;
                    self.osd_state.show_speed_menu = false;
                    self.osd_state.show_subtitles_menu = false;
                }
                self.osd_state.on_mouse_move();
                if self.is_fullscreen {
                    self.sync_player_viewport();
                }
                Task::none()
            }

            Message::SelectQuality(itag) => {
                self.osd_state.selected_quality_itag = itag;
                self.osd_state.show_qualities = false;
                self.osd_state.first_frame_rendered = false;

                if let (Some(player), Some(details)) = (&self.player, &self.watch_details) {
                    if let Some(quality) = details.video_streams.iter().find(|s| s.itag == itag) {
                        let (codec_tag, pref_codec) = if quality.codecs.starts_with("av01") {
                            ("AV1", PreferredCodec::Av1)
                        } else if quality.codecs.starts_with("vp9") || quality.codecs.starts_with("vp09") {
                            ("VP9", PreferredCodec::Vp9)
                        } else {
                            ("H264", PreferredCodec::H264)
                        };
                        self.osd_state.selected_quality_label = format!("{} ({})", quality.quality_label, codec_tag);

                        if self.osd_state.set_as_default_quality {
                            let pref_res = if quality.height >= 4000 {
                                PreferredResolution::Res8K
                            } else if quality.height >= 2000 {
                                PreferredResolution::Res4K
                            } else if quality.height >= 1300 {
                                PreferredResolution::Res1440p
                            } else if quality.height >= 950 {
                                PreferredResolution::Res1080p
                            } else {
                                PreferredResolution::Res720p
                            };
                            self.config.preferred_codec = pref_codec;
                            self.config.preferred_resolution = pref_res;
                            self.osd_state.preferred_codec = pref_codec;
                            self.osd_state.preferred_resolution = pref_res;
                            let config_clone = self.config.clone();
                            std::thread::Builder::new()
                                .name("save-default-qual".into())
                                .spawn(move || config_clone.save())
                                .ok();
                        }

                        let video_uri = quality.playback_uri("v");
                        let audio_uri = details
                            .audio_streams
                            .iter()
                            .find(|a| a.itag == self.osd_state.selected_audio_itag && a.audio_track_id == self.osd_state.selected_audio_track_id)
                            .or_else(|| select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang))
                            .map(|s| s.playback_uri("a"));
                        player.set_stream_buffer_profile(quality.height, self.power_profile);
                        let _ = player.switch_resolution(&video_uri, audio_uri.as_deref());
                        self.sync_player_viewport();
                    }
                }
                Task::none()
            }

            Message::ToggleAudioMenu => {
                self.osd_state.show_audio_menu = !self.osd_state.show_audio_menu;
                if self.osd_state.show_audio_menu {
                    self.osd_state.show_qualities = false;
                    self.osd_state.show_speed_menu = false;
                    self.osd_state.show_subtitles_menu = false;
                }
                self.osd_state.on_mouse_move();
                if self.is_fullscreen {
                    self.sync_player_viewport();
                }
                Task::none()
            }

            Message::SelectAudioTrack(idx) => {
                self.osd_state.show_audio_menu = false;

                if let (Some(player), Some(details)) = (&self.player, &self.watch_details) {
                    if let Some(audio) = details.audio_streams.get(idx) {
                        self.osd_state.selected_audio_itag = audio.itag;
                        self.osd_state.selected_audio_track_id = audio.audio_track_id.clone();
                        self.osd_state.selected_audio_label = audio.audio_track_name.clone();

                        let audio_uri = audio.playback_uri("a");
                        let video_uri = details
                            .video_streams
                            .iter()
                            .find(|v| v.itag == self.osd_state.selected_quality_itag)
                            .or_else(|| details.video_streams.first())
                            .map(|v| v.playback_uri("v"))
                            .unwrap_or_default();

                        if !video_uri.is_empty() {
                            let _ = player.switch_resolution(&video_uri, Some(&audio_uri));
                            self.sync_player_viewport();
                        }
                    }
                }
                Task::none()
            }

            Message::ToggleSpeedMenu => {
                self.osd_state.show_speed_menu = !self.osd_state.show_speed_menu;
                if self.osd_state.show_speed_menu {
                    self.osd_state.show_qualities = false;
                    self.osd_state.show_audio_menu = false;
                    self.osd_state.show_subtitles_menu = false;
                }
                self.osd_state.on_mouse_move();
                if self.is_fullscreen {
                    self.sync_player_viewport();
                }
                Task::none()
            }

            Message::ChangePlaybackRate(rate) => {
                self.osd_state.playback_rate = rate;
                self.osd_state.show_speed_menu = false;
                if let Some(player) = &self.player {
                    player.set_playback_rate(rate);
                }
                if self.is_fullscreen {
                    self.sync_player_viewport();
                }
                Task::none()
            }

            Message::ToggleCaptions => {
                self.osd_state.show_subtitles_menu = !self.osd_state.show_subtitles_menu;
                if self.osd_state.show_subtitles_menu {
                    self.osd_state.show_qualities = false;
                    self.osd_state.show_audio_menu = false;
                    self.osd_state.show_speed_menu = false;
                }
                self.osd_state.on_mouse_move();
                if self.is_fullscreen {
                    self.sync_player_viewport();
                }
                Task::none()
            }

            Message::SelectCaptionTrack(opt_idx) => {
                self.osd_state.show_subtitles_menu = false;
                if self.is_fullscreen {
                    self.sync_player_viewport();
                }

                match opt_idx {
                    None => {
                        self.osd_state.selected_caption_lang = None;
                        self.osd_state.current_subtitle_text.clear();
                        self.active_subtitles.clear();
                        self.config.subtitles_enabled = false;
                        self.config.save_async();
                        Task::none()
                    }
                    Some(idx) => {
                        if let Some(details) = &self.watch_details {
                            if let Some(track) = details.caption_tracks.get(idx) {
                                self.osd_state.selected_caption_lang = Some(track.name.clone());
                                self.config.subtitles_enabled = true;
                                self.config.preferred_caption_lang = Some(track.language_code.clone());
                                self.config.save_async();
                                let base_url = track.base_url.clone();
                                let it = self.innertube.clone();
                                let vid = details.video_id.clone();
                                return Task::perform(
                                    async move {
                                        let cues = it.fetch_captions(&base_url).await.map_err(|e| e.to_string());
                                        (vid, cues)
                                    },
                                    |(vid, res)| Message::CaptionsLoaded(vid, res),
                                );
                            }
                        }
                        Task::none()
                    }
                }
            }

            Message::CaptionsLoaded(vid, res) => {
                if self.playing_video_id.as_deref() != Some(&vid) {
                    return Task::none();
                }
                match res {
                    Ok(cues) => {
                        self.active_subtitles = cues;
                    }
                    Err(e) => {
                        eprintln!("[Captions] Error loading captions: {e}");
                        self.osd_state.selected_caption_lang = None;
                    }
                }
                Task::none()
            }

            Message::CommentsLoaded(req_id, vid, res) => {
                if req_id != self.current_request_id {
                    return Task::none();
                }
                let mut avatar_urls = Vec::new();
                if let Ok(comments) = res {
                    if let Some(details) = &mut self.watch_details {
                        if details.video_id == vid {
                            Arc::make_mut(details).comments = comments;
                            avatar_urls = details
                                .comments
                                .iter()
                                .map(|c| c.author_avatar.clone())
                                .filter(|u| !u.is_empty())
                                .collect();
                        }
                    }
                }
                let mut tasks = Vec::new();
                for url in avatar_urls {
                    if let Some(t) = self.queue_thumbnail_download(&url) {
                        tasks.push(t);
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }

            Message::RydCountsLoaded(vid, dislikes, likes) => {
                if let Some(details) = &mut self.watch_details {
                    if details.video_id == vid {
                        let details = Arc::make_mut(details);
                        if !dislikes.is_empty() {
                            details.dislikes_str = dislikes;
                        }
                        if !likes.is_empty()
                            && (details.likes_str.is_empty() || details.likes_str == "Me gusta")
                        {
                            details.likes_str = likes;
                        }
                    }
                }
                Task::none()
            }

            Message::ToggleTheater => {
                self.theater_mode = !self.theater_mode;
                self.config.theater_mode = self.theater_mode;
                self.config.save_async();
                self.sync_player_viewport();
                Task::none()
            }

            Message::ToggleFullscreen => {
                let was_fullscreen = self.is_fullscreen;
                let initial_rect = if was_fullscreen {
                    (0.0, 0.0, self.window_size.0, self.window_size.1)
                } else {
                    self.get_windowed_player_rect()
                };

                self.is_fullscreen = !self.is_fullscreen;
                self.osd_state.on_mouse_move();

                self.fullscreen_anim = Some((
                    std::time::Instant::now(),
                    self.is_fullscreen,
                    initial_rect,
                ));

                if self.is_fullscreen {
                    self.current_view = ViewMode::VideoFullscreen;
                    self.sync_player_viewport();
                    let cursor_task = self.update_fullscreen_cursor_visibility();
                    if let Some(id) = self.main_window_id {
                        Task::batch([window::change_mode(id, Mode::Fullscreen), cursor_task])
                    } else {
                        cursor_task
                    }
                } else {
                    if let ViewMode::VideoFullscreen = self.current_view {
                        if let Some(details) = &self.watch_details {
                            self.current_view = ViewMode::Watch(details.video_id.clone());
                        } else {
                            self.current_view = ViewMode::Home;
                        }
                    }
                    self.sync_player_viewport();
                    let cursor_task = self.update_fullscreen_cursor_visibility();
                    if let Some(id) = self.main_window_id {
                        Task::batch([window::change_mode(id, Mode::Windowed), window::set_cursor_visible(id, true), cursor_task])
                    } else {
                        cursor_task
                    }
                }
            }

            Message::TogglePip => {
                if self.pip_window_id.is_some() {
                    return self.update(Message::ClosePip);
                }

                let pip_details = self
                    .playing_video_id
                    .as_ref()
                    .and_then(|vid| {
                        self.watch_details
                            .as_ref()
                            .filter(|d| &d.video_id == vid)
                            .cloned()
                            .or_else(|| self.tab_details_cache.get(vid).cloned())
                    })
                    .or_else(|| self.watch_details.clone());

                let Some(details) = pip_details else {
                    return Task::none();
                };

                self.pip_watch_details = Some(details.clone());
                self.pip_surface_handle = 0;
                self.last_pip_video_dims = self.player.as_ref().map(|p| p.get_video_dims()).unwrap_or((0, 0));
                self.last_pip_resize_edge = None;

                let ratio = self.current_video_aspect_ratio();
                let (base_w, base_h) = if let Some((saved_w, saved_h)) = self.config.pip_size {
                    if ratio < 1.0 {
                        let h = saved_h.max(saved_w).clamp(240.0, 1080.0);
                        (h * ratio, h)
                    } else {
                        let w = saved_w.max(saved_h).clamp(240.0, 1920.0);
                        (w, w / ratio)
                    }
                } else if ratio < 1.0 {
                    (240.0, (240.0 / ratio).round())
                } else {
                    (480.0, (480.0 / ratio).round())
                };

                let (final_pip_w, final_pip_h) = self.compute_pip_aspect_size(base_w, base_h, None);

                self.pip_window_size = (final_pip_w, final_pip_h);
                self.pip_cursor_hovered = true;

                if let Some(player) = &self.player {
                    player.set_underlay(true);
                    player.set_viewport(0, 0, final_pip_w as i32, final_pip_h as i32);
                    player.set_rendering_active(true);
                }

                let initial_pos = self.config.pip_position.or_else(get_kwin_pip_position);
                let pip_settings = Settings {
                    position: if let Some((x, y)) = initial_pos {
                        window::Position::Specific(iced::Point::new(x, y))
                    } else {
                        window::Position::Centered
                    },
                    size: Size::new(final_pip_w, final_pip_h),
                    min_size: Some(Size::new(135.0, 135.0)),
                    #[cfg(target_os = "windows")]
                    transparent: false,
                    #[cfg(not(target_os = "windows"))]
                    transparent: true,
                    resizable: true,
                    decorations: false,
                    level: window::Level::AlwaysOnTop,
                    icon: load_app_icon(),
                    ..Settings::default()
                };

                let (pip_id, open_task) = window::open(pip_settings);
                self.pip_window_id = Some(pip_id);
                self.last_pip_toggle = Some(std::time::Instant::now());

                let disp_addr = self.main_window_handles.0;
                let handle_task = open_task
                    .then(move |pip_id| {
                        window::run_with_handle(pip_id, move |handle| {
                            let surf_addr = match handle.as_raw() {
                                RawWindowHandle::Wayland(h) => h.surface.as_ptr() as usize,
                                _ => 0usize,
                            };
                            (disp_addr, surf_addr)
                        })
                    })
                    .map(|(disp, surf)| Message::PipHandleAcquired(disp, surf));

                let mut tasks = vec![handle_task];
                if self.is_fullscreen {
                    self.is_fullscreen = false;
                    if let Some(details) = &self.watch_details {
                        self.current_view = ViewMode::Watch(details.video_id.clone());
                    }
                    if let Some(id) = self.main_window_id {
                        tasks.push(window::change_mode(id, Mode::Windowed));
                    }
                }
                return Task::batch(tasks);
            }

            Message::OpenSubscriptions => {
                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.show_auth_modal = false;
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Subscriptions;
                self.active_tab_idx = None;
                self.show_suggestions = false;

                // Show the last loaded feed instantly, then refresh silently if stale.
                let has_cache = !self.cached_subscriptions.is_empty();
                if has_cache {
                    self.home_videos = self.cached_subscriptions.clone();
                    self.is_page_loading = false;
                    self.view_transition_start = None;
                    self.view_transition_alpha = 0.0;
                    self.trigger_view_fade();
                } else {
                    self.home_videos.clear();
                    self.trigger_blur_loading();
                }
                self.sync_player_viewport();

                let scroll_top = self.reset_home_scroll_task();
                let is_fresh = self
                    .subscriptions_loaded_at
                    .map(|t| t.elapsed() < FEED_CACHE_TTL)
                    .unwrap_or(false);
                if self.subscriptions_refreshing || (has_cache && is_fresh) {
                    return scroll_top;
                }

                self.subscriptions_refreshing = true;
                let it = self.innertube.clone();
                let sub_task = Task::perform(
                    async move { it.get_subscriptions_feed().await.map_err(|e| e.to_string()) },
                    Message::SubscriptionsLoaded,
                );
                return Task::batch([sub_task, scroll_top]);
            }

            Message::SubscriptionsLoaded(res) => {
                self.subscriptions_refreshing = false;
                let is_current = matches!(self.current_view, ViewMode::Subscriptions);
                let was_loading = self.is_page_loading;
                if was_loading && is_current {
                    self.trigger_unblur_transition();
                }
                match res {
                    Ok(videos) => {
                        self.session_expired = false;
                        self.auth_status = "[OK] Sesión activa de YouTube".to_string();
                        self.subscriptions_loaded_at = Some(std::time::Instant::now());
                        self.cached_subscriptions = videos.clone();
                        if !is_current {
                            return Task::none();
                        }
                        let urls: Vec<(String, String)> = videos
                            .iter()
                            .map(|v| (v.thumbnail_url.clone(), v.channel_avatar.clone()))
                            .collect();
                        self.home_videos = videos;
                        let mut tasks = Vec::new();
                        for (t_url, a_url) in urls {
                            if let Some(t) = self.queue_thumbnail_download(&t_url) {
                                tasks.push(t);
                            }
                            if !a_url.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download(&a_url) {
                                    tasks.push(t);
                                }
                            }
                        }
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(err) => {
                        if err.contains("SESSION_EXPIRED") {
                            return self.update(Message::SessionExpired);
                        }
                        eprintln!("[Mitub] Error al cargar suscripciones de YouTube: {err}");
                    }
                }
                Task::none()
            }

            Message::OpenHistory => {
                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.show_auth_modal = false;
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::History;
                self.active_tab_idx = None;
                self.show_suggestions = false;

                // Instant cached history; refresh in the background when stale.
                let has_cache = !self.cached_history.is_empty();
                if has_cache {
                    self.home_videos = self.cached_history.clone();
                    self.is_page_loading = false;
                    self.view_transition_start = None;
                    self.view_transition_alpha = 0.0;
                    self.trigger_view_fade();
                } else {
                    self.home_videos.clear();
                    self.trigger_blur_loading();
                }
                self.sync_player_viewport();

                let scroll_top = self.reset_home_scroll_task();
                let is_fresh = self
                    .history_loaded_at
                    .map(|t| t.elapsed() < FEED_CACHE_TTL)
                    .unwrap_or(false);
                if self.history_refreshing || (has_cache && is_fresh) {
                    return scroll_top;
                }

                self.history_refreshing = true;
                let it = self.innertube.clone();
                let hist_task = Task::perform(
                    async move { it.get_history().await.map_err(|e| e.to_string()) },
                    Message::HistoryLoaded,
                );
                return Task::batch([hist_task, scroll_top]);
            }

            Message::HistoryLoaded(res) => {
                self.history_refreshing = false;
                let is_current = matches!(self.current_view, ViewMode::History);
                let was_loading = self.is_page_loading;
                if was_loading && is_current {
                    self.trigger_unblur_transition();
                }
                match res {
                    Ok(mut videos) => {
                        self.session_expired = false;
                        self.auth_status = "[OK] Sesión activa de YouTube".to_string();
                        // Merge recent local history items at the top if not yet indexed by YouTube FEhistory
                        let mut prepended = Vec::new();
                        for h in self.config.local_history.iter().take(15) {
                            if !videos.iter().any(|v| v.video_id == h.video_id) {
                                prepended.push(VideoCard {
                                    video_id: h.video_id.clone(),
                                    title: h.title.clone(),
                                    channel_name: h.channel_name.clone(),
                                    channel_id: h.channel_id.clone(),
                                    channel_avatar: h.channel_avatar.clone(),
                                    views_str: "Visto recientemente".to_string(),
                                    published_str: String::new(),
                                    duration_str: h.duration_str.clone(),
                                    thumbnail_url: h.thumbnail_url.clone(),
                                    is_live: false,
                                    is_members_only: false,
                                    meta_suffix: " • Visto recientemente".to_string(),
                                });
                            }
                        }
                        if !prepended.is_empty() {
                            prepended.append(&mut videos);
                            videos = prepended;
                        }

                        self.history_loaded_at = Some(std::time::Instant::now());
                        self.cached_history = videos.clone();
                        if !is_current {
                            return Task::none();
                        }

                        let urls: Vec<(String, String)> = videos
                            .iter()
                            .map(|v| (v.thumbnail_url.clone(), v.channel_avatar.clone()))
                            .collect();
                        self.home_videos = videos;
                        let mut tasks = Vec::new();
                        for (t_url, a_url) in urls {
                            if let Some(t) = self.queue_thumbnail_download(&t_url) {
                                tasks.push(t);
                            }
                            if !a_url.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download(&a_url) {
                                    tasks.push(t);
                                }
                            }
                        }
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(err) => {
                        if err.contains("SESSION_EXPIRED") {
                            return self.update(Message::SessionExpired);
                        }
                        eprintln!("[Mitub] Error al cargar historial de la cuenta de YouTube (usando respaldo local): {err}");
                        if self.cached_history.is_empty() && !self.config.local_history.is_empty() {
                            let fallback: Vec<VideoCard> = self
                                .config
                                .local_history
                                .iter()
                                .map(|h| VideoCard {
                                    video_id: h.video_id.clone(),
                                    title: h.title.clone(),
                                    channel_name: h.channel_name.clone(),
                                    channel_id: h.channel_id.clone(),
                                    channel_avatar: h.channel_avatar.clone(),
                                    views_str: String::new(),
                                    published_str: String::new(),
                                    duration_str: h.duration_str.clone(),
                                    thumbnail_url: h.thumbnail_url.clone(),
                                    is_live: false,
                                    is_members_only: false,
                                    meta_suffix: String::new(),
                                })
                                .collect();
                            self.cached_history = fallback.clone();
                            if is_current {
                                self.home_videos = fallback;
                            }
                        }
                    }
                }
                Task::none()
            }

            Message::OpenPlaylists => {
                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.show_auth_modal = false;
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Playlists;
                self.active_tab_idx = None;
                self.trigger_blur_loading();
                self.show_suggestions = false;
                self.sync_player_viewport();

                let scroll_top = self.reset_home_scroll_task();
                let it = self.innertube.clone();
                let pl_task = Task::perform(
                    async move { it.get_playlists_feed().await.map_err(|e| e.to_string()) },
                    Message::PlaylistsLoaded,
                );
                return Task::batch([pl_task, scroll_top]);
            }

            Message::PlaylistsLoaded(res) => {
                self.trigger_unblur_transition();
                match res {
                    Ok(videos) => {
                        self.session_expired = false;
                        self.auth_status = "[OK] Sesión activa de YouTube".to_string();
                        if !matches!(self.current_view, ViewMode::Playlists) {
                            return Task::none();
                        }
                        self.trigger_unblur_transition();
                        let urls: Vec<(String, String)> = videos
                            .iter()
                            .map(|v| (v.thumbnail_url.clone(), v.channel_avatar.clone()))
                            .collect();
                        self.home_videos = videos;
                        let mut tasks = Vec::new();
                        for (t_url, a_url) in urls {
                            if let Some(t) = self.queue_thumbnail_download(&t_url) {
                                tasks.push(t);
                            }
                            if !a_url.is_empty() {
                                if let Some(t) = self.queue_thumbnail_download(&a_url) {
                                    tasks.push(t);
                                }
                            }
                        }
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(err) => {
                        if err.contains("SESSION_EXPIRED") {
                            return self.update(Message::SessionExpired);
                        }
                        eprintln!("[Mitub] Error al cargar playlists de YouTube: {err}");
                    }
                }
                Task::none()
            }

            Message::UserProfileLoaded(url_opt, name_opt) => {
                if url_opt.is_none() && name_opt.is_none() {
                    let session = self.auth_session.try_read().ok().map(|r| r.clone());
                    if let Some(session) = session {
                        if session.is_authenticated() {
                            // A failed profile request can be a transient network
                            // error. Confirm against the account endpoint before
                            // wiping the saved session from disk.
                            return Task::perform(
                                async move { session.verify_active_session().await },
                                Message::AuthValidated,
                            );
                        }
                    }
                    return Task::none();
                }
                if let Some(name) = name_opt {
                    self.session_expired = false;
                    self.user_display_name = Some(name.clone());
                    self.config.cached_user_name = Some(name.clone());
                    crate::accounts::update_active_profile(&name, url_opt.as_deref());
                    self.accounts_manifest = crate::accounts::manifest();
                    self.config.save_async();
                    if let Some(task) = self.merge_duplicate_accounts() {
                        return task;
                    }
                }
                if let Some(url) = url_opt {
                    self.user_avatar_url = Some(url.clone());
                    self.config.cached_avatar_url = Some(url.clone());
                    crate::accounts::update_active_profile(
                        self.user_display_name.as_deref().unwrap_or(""),
                        Some(&url),
                    );
                    self.accounts_manifest = crate::accounts::manifest();
                    self.config.save_async();
                    if let Some(task) = self.merge_duplicate_accounts() {
                        return task;
                    }
                    let it = self.innertube.clone();
                    return Task::perform(
                        async move {
                            if let Some(bytes) = it.fetch_thumbnail_bytes(&url).await {
                                tokio::task::spawn_blocking(move || {
                                    if let Ok(img) = image_crate::load_from_memory(&bytes) {
                                        let resized = img.thumbnail(96, 96);
                                        let rgba = resized.to_rgba8();
                                        let (w, h) = rgba.dimensions();
                                        Some(image::Handle::from_rgba(w, h, rgba.into_raw()))
                                    } else {
                                        None
                                    }
                                })
                                .await
                                .ok()
                                .flatten()
                            } else {
                                None
                            }
                        },
                        |opt_handle| {
                            if let Some(handle) = opt_handle {
                                Message::UserAvatarDownloaded(handle)
                            } else {
                                Message::Tick
                            }
                        },
                    );
                }
                Task::none()
            }

            Message::UserAvatarDownloaded(handle) => {
                self.user_avatar_handle = Some(handle);
                Task::none()
            }

            Message::AddToQueue(video) => {
                if !self.playback_queue.iter().any(|v| v.video_id == video.video_id) {
                    self.playback_queue.push(video);
                }
                Task::none()
            }

            Message::RemoveFromQueue(idx) => {
                if idx < self.playback_queue.len() {
                    self.playback_queue.remove(idx);
                }
                Task::none()
            }

            Message::ClearQueue => {
                self.playback_queue.clear();
                Task::none()
            }

            Message::ToggleAutoplay => {
                self.autoplay_next = !self.autoplay_next;
                self.config.autoplay_next = self.autoplay_next;
                self.config.save_async();
                Task::none()
            }

            Message::SetPreferredResolution(res) => {
                self.config.preferred_resolution = res;
                self.osd_state.preferred_resolution = res;
                self.config.save_async();
                if let Some(best_itag) = self.watch_details.as_ref().and_then(|details| {
                    select_best_stream(&details.video_streams, &self.config).map(|s| s.itag)
                }) {
                    return self.update(Message::SelectQuality(best_itag));
                }
                Task::none()
            }

            Message::SetPreferredCodec(codec) => {
                self.config.preferred_codec = codec;
                self.osd_state.preferred_codec = codec;
                self.config.save_async();
                if let Some(best_itag) = self.watch_details.as_ref().and_then(|details| {
                    select_best_stream(&details.video_streams, &self.config).map(|s| s.itag)
                }) {
                    return self.update(Message::SelectQuality(best_itag));
                }
                Task::none()
            }

            Message::SetPreferredAudioLanguage(pref) => {
                self.config.preferred_audio_lang = pref;
                self.config.save_async();
                if let Some(details) = &self.watch_details {
                    if let Some(best) = select_best_audio_stream(&details.audio_streams, pref) {
                        if let Some(idx) = details.audio_streams.iter().position(|s| s.audio_track_id == best.audio_track_id && s.itag == best.itag) {
                            return self.update(Message::SelectAudioTrack(idx));
                        }
                    }
                }
                Task::none()
            }

            Message::SetCardStyle(style) => {
                self.config.card_style = style;
                self.config.save_async();
                self.thumbnail_cache.clear();
                self.blurred_thumbnails.clear();
                self.in_flight_thumbnails.clear();
                let mut urls = Vec::new();
                for v in &self.home_videos {
                    urls.push(v.thumbnail_url.clone());
                    urls.push(v.channel_avatar.clone());
                }
                if let Some(details) = &self.watch_details {
                    for v in &details.recommended_videos {
                        urls.push(v.thumbnail_url.clone());
                    }
                }
                let mut tasks = Vec::new();
                for u in urls {
                    if let Some(t) = self.queue_thumbnail_download(&u) {
                        tasks.push(t);
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }

            Message::SetHomeColumns(cols) => {
                self.config.home_columns = cols;
                self.config.save_async();
                Task::none()
            }

            Message::ToggleAutoPipOnUnfocus => {
                self.config.auto_pip_on_unfocus = !self.config.auto_pip_on_unfocus;
                self.config.save_async();
                Task::none()
            }

            Message::ToggleCloseToTray => {
                self.config.close_to_tray = !self.config.close_to_tray;
                self.config.save_async();
                crate::tray::set_tray_visible(self.config.close_to_tray);
                Task::none()
            }

            Message::ToggleTrayWindow => {
                let window_visible = self.main_window_id.is_some()
                    && !self.is_window_hidden
                    && !self.is_window_minimized;

                // Left click on the tray: visible+focused -> hide; otherwise
                // restore and bring the window to the foreground.
                if window_visible && self.is_window_focused {
                    if let Some(main_id) = self.main_window_id {
                        self.is_window_hidden = true;
                        self.main_window_id = None;
                        self.save_session();
                        self.config.save();
                        if !self.is_fullscreen && self.pip_window_id.is_none() {
                            save_window_state(self.window_size.0, self.window_size.1, self.is_maximized);
                        }
                        let closing_main_surf = std::mem::replace(&mut self.main_window_handles.1, 0);
                        if let Some(player) = &self.player {
                            if self.pip_window_id.is_none() {
                                player.set_rendering_active(false);
                                player.detach_surface_sync(closing_main_surf, 0);
                            }
                        }
                        crate::tray::set_tray_visible(true);
                        return window::close(main_id);
                    }
                    Task::none()
                } else {
                    self.update(Message::RestoreFromTray)
                }
            }

            Message::RestoreFromTray => {                // Keep tray icon visible if close_to_tray is enabled in settings
                if !self.config.close_to_tray {
                    crate::tray::set_tray_visible(false);
                }
                if let Some(main_id) = self.main_window_id {
                    self.is_window_hidden = false;
                    self.focused_window = Some(main_id);
                    self.is_window_focused = true;
                    self.is_window_minimized = false;
                    if let Some(player) = &self.player {
                        player.set_rendering_active(true);
                        self.sync_player_viewport();
                    }
                    activate_kwin_main_window();
                    return Task::batch([
                        window::set_visible(main_id, true),
                        window::minimize(main_id, false),
                        window::gain_focus(main_id),
                    ]);
                } else {
                    return self.open_main_window();
                }
            }

            Message::QuitApp => {
                self.finish_active_watch_session();
                if self.pip_window_id.is_some() {
                    trigger_save_kwin_pip_position();
                }
                self.save_session();
                self.config.save();
                if !self.is_fullscreen && self.pip_window_id.is_none() {
                    save_window_state(self.window_size.0, self.window_size.1, self.is_maximized);
                }
                if let Some(player) = self.player.as_ref() {
                    player.shutdown_sync();
                }
                std::process::exit(0);
            }

            Message::NoOp => Task::none(),

            Message::SetAppTheme(theme) => {
                self.config.theme = theme;
                ui::theme::set_amoled_mode(theme == AppTheme::Amoled);
                self.config.save_async();
                Task::none()
            }

            Message::HeaderDragPressed => {
                if !self.config.custom_titlebar {
                    return Task::none();
                }
                let now = std::time::Instant::now();
                if let Some(prev) = self.last_header_click {
                    if now.duration_since(prev) < Duration::from_millis(320) {
                        self.last_header_click = None;
                        self.header_drag_pending = None;
                        return self.update(Message::ToggleMaximizeMainWindow);
                    }
                }
                self.last_header_click = Some(now);
                if let Some(main_id) = self.main_window_id {
                    if self.is_maximized {
                        if let Some(pos) = self.last_cursor_pos {
                            self.header_drag_pending = Some((now, pos));
                        }
                    } else {
                        return window::drag(main_id);
                    }
                }
                Task::none()
            }

            Message::TabPressed(idx) => {
                if idx < self.tabs.len() {
                    let cursor_x = self.last_cursor_pos.map(|p| p.x).unwrap_or(0.0);
                    self.tab_drag = Some(TabDragState {
                        tab_idx: idx,
                        start_x: cursor_x,
                        current_x: cursor_x,
                        has_moved: false,
                    });
                    if self.active_tab_idx != Some(idx) {
                        return self.update(Message::SelectTab(idx));
                    }
                }
                Task::none()
            }

            Message::HeaderRightClicked => {
                if !self.config.custom_titlebar {
                    return Task::none();
                }
                if let Some(main_id) = self.main_window_id {
                    return window::show_system_menu(main_id);
                }
                Task::none()
            }

            Message::MinimizeMainWindow => {
                if let Some(main_id) = self.main_window_id {
                    if !self.config.auto_pip_on_unfocus && self.pip_window_id.is_none() {
                        self.is_window_minimized = true;
                        if let Some(player) = &self.player {
                            player.set_rendering_active(false);
                        }
                    }
                    return window::minimize(main_id, true);
                }
                Task::none()
            }

            Message::ToggleMaximizeMainWindow => {
                if let Some(main_id) = self.main_window_id {
                    self.is_maximized = !self.is_maximized;
                    if !self.is_fullscreen && self.pip_window_id.is_none() {
                        save_window_state(self.window_size.0, self.window_size.1, self.is_maximized);
                    }
                    return window::maximize(main_id, self.is_maximized);
                }
                Task::none()
            }

            Message::CloseMainWindow => {
                if let Some(main_id) = self.main_window_id {
                    return self.update(Message::EventOccurred(
                        iced::Event::Window(iced::window::Event::CloseRequested),
                        main_id,
                    ));
                }
                Task::none()
            }

            Message::StartMainWindowResize(edge) => {
                if !self.config.custom_titlebar || self.is_maximized || self.is_fullscreen {
                    return Task::none();
                }
                if let Some(main_id) = self.main_window_id {
                    use iced::window::ResizeEdge as E;
                    let e = match edge {
                        PipResizeEdge::Right => E::East,
                        PipResizeEdge::Left => E::West,
                        PipResizeEdge::Top => E::North,
                        PipResizeEdge::Bottom => E::South,
                        PipResizeEdge::TopRight => E::NorthEast,
                        PipResizeEdge::TopLeft => E::NorthWest,
                        PipResizeEdge::BottomRight => E::SouthEast,
                        PipResizeEdge::BottomLeft => E::SouthWest,
                    };
                    return window::drag_resize(main_id, e);
                }
                Task::none()
            }

            Message::ToggleCustomTitlebar => {
                self.config.custom_titlebar = !self.config.custom_titlebar;
                self.config.save_async();
                if let Some(main_id) = self.main_window_id {
                    return window::toggle_decorations(main_id);
                }
                Task::none()
            }

            Message::ToggleTabTwoRows => {
                self.config.tab_two_rows = !self.config.tab_two_rows;
                self.config.save_async();
                // Measurements from the single-row layout are no longer valid.
                self.tabs_scroll_x = 0.0;
                self.tabs_max_scroll_x = 0.0;
                self.tabs_viewport_width = 0.0;
                self.tabs_first_row_width = 0.0;
                self.sync_player_viewport();
                iced::widget::scrollable::scroll_to(
                    iced::widget::scrollable::Id::new("tabs_scrollable"),
                    iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }

            Message::ToggleSubscriptionsSidebar => {
                self.config.show_subscriptions_sidebar = !self.config.show_subscriptions_sidebar;
                self.config.save_async();
                if self.config.show_subscriptions_sidebar && self.subscribed_channels.is_empty() {
                    let it = self.innertube.clone();
                    return Task::perform(
                        async move { it.get_subscribed_channels().await },
                        Message::SubscribedChannelsLoaded,
                    );
                }
                Task::none()
            }

            Message::SubscribedChannelsLoaded(channels) => {
                self.subscribed_channels = channels;
                let avatar_urls: Vec<String> = self
                    .subscribed_channels
                    .iter()
                    .take(60)
                    .filter(|ch| !ch.avatar_url.is_empty())
                    .map(|ch| ch.avatar_url.clone())
                    .collect();
                let mut tasks = Vec::new();
                for url in avatar_urls {
                    if let Some(t) = self.queue_thumbnail_download(&url) {
                        tasks.push(t);
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }

            Message::CardHoverEnter(vid) => {
                if self.hovered_card_id.as_deref() != Some(vid.as_str()) {
                    if self.hover_preview_video_id.as_deref() != Some(vid.as_str()) {
                        self.stop_hover_preview();
                    }
                    self.hovered_card_id = Some(vid.clone());
                    self.hover_anim_card_id = Some(vid);
                    self.hover_started_at = Some(std::time::Instant::now());
                    self.hover_anim_progress = self.hover_anim_progress.min(0.25);
                }
                Task::none()
            }

            Message::CardHoverExit(vid) => {
                if self.hovered_card_id.as_deref() == Some(vid.as_str()) {
                    self.hovered_card_id = None;
                    self.hover_started_at = None;
                    self.stop_hover_preview();
                }
                Task::none()
            }

            Message::HoverPreviewStreamReady(vid, stream_opt) => {
                if self.hovered_card_id.as_deref() == Some(vid.as_str())
                    && matches!(self.current_view, ViewMode::Home)
                {
                    if let Some((v_url, a_url, dur)) = stream_opt {
                        self.stop_hover_preview();
                        self.hover_preview_muted = true;
                        self.hover_preview_requested_id = Some(vid.clone());
                        if let Ok(preview_player) = player::HoverPreviewPlayer::start(v_url, a_url, true) {
                            self.hover_preview_player = Some(preview_player);
                            self.hover_preview_video_id = Some(vid);
                            self.hover_preview_dur = dur;
                            self.hover_preview_pos = 0.0;
                            self.hover_preview_frame = None;
                        }
                    }
                }
                Task::none()
            }

            Message::ToggleHoverPreviewMute => {
                self.hover_preview_muted = !self.hover_preview_muted;
                if let Some(p) = &self.hover_preview_player {
                    p.set_muted(self.hover_preview_muted);
                }
                Task::none()
            }

            Message::SeekHoverPreview(frac) => {
                if let Some(p) = &self.hover_preview_player {
                    p.seek_to_fraction(frac as f64);
                    if self.hover_preview_dur > 0.0 {
                        self.hover_preview_pos = (frac as f64).clamp(0.0, 1.0) * self.hover_preview_dur;
                    }
                }
                Task::none()
            }

            Message::ToggleIncognito => {
                self.config.incognito_mode = !self.config.incognito_mode;
                self.innertube.set_incognito(self.config.incognito_mode);
                if self.config.incognito_mode {
                    self.finish_active_watch_session();
                    self.active_watch_session = None;
                } else if let Some(vid) = &self.playing_video_id {
                    let it = self.innertube.clone();
                    let v = vid.clone();
                    let dur_s = self.osd_state.duration_secs as f64;
                    return Task::perform(
                        async move {
                            it.start_watch_session(&v, dur_s).await.map(|(cpn, wt_url)| (v, cpn, wt_url))
                        },
                        Message::WatchSessionStarted,
                    );
                }
                self.config.save_async();
                Task::none()
            }

            Message::WatchSessionStarted(res) => {
                if let Some((vid, cpn, wt_url)) = res {
                    if self.playing_video_id.as_deref() == Some(&vid) && !self.config.incognito_mode {
                        self.active_watch_session = Some(ActiveWatchSession {
                            video_id: vid,
                            cpn,
                            watchtime_url: wt_url,
                            duration_secs: self.osd_state.duration_secs as f64,
                            last_reported_secs: 1.0,
                            last_heartbeat_instant: std::time::Instant::now(),
                        });
                    }
                }
                Task::none()
            }

            Message::ScalePip(scale) => {
                if let Some(pip_id) = self.pip_window_id {
                    self.last_pip_resize_edge = None;
                    let (cur_w, cur_h) = self.pip_window_size;
                    let (new_w, new_h) = self.compute_pip_aspect_size(cur_w * scale, cur_h * scale, None);
                    self.pip_window_size = (new_w, new_h);
                    self.config.pip_size = Some((new_w, new_h));
                    self.config.save_async();
                    if let Some(player) = &self.player {
                        player.set_underlay(true);
                        player.set_viewport(0, 0, new_w as i32, new_h as i32);
                    }
                    return window::resize(pip_id, Size::new(new_w, new_h));
                }
                Task::none()
            }

            Message::OpenUrl(url) => {
                let video_id_opt = extract_youtube_video_id(&url);

                if let Some(vid) = video_id_opt {
                    if !vid.is_empty() {
                        return self.update(Message::OpenVideo(vid));
                    }
                }

                open_external_url(&url);
                Task::none()
            }

            Message::IpcUrlReceived(raw_url) => {
                let trimmed = raw_url.trim();
                if trimmed.eq_ignore_ascii_case("RESTORE") || trimmed.is_empty() {
                    return self.update(Message::RestoreFromTray);
                }

                let video_id_opt = extract_youtube_video_id(trimmed).or_else(|| {
                    if trimmed.len() >= 10 && trimmed.len() <= 12 && trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                        Some(trimmed.to_string())
                    } else {
                        None
                    }
                });

                let mut tasks = Vec::new();
                if let Some(main_id) = self.main_window_id {
                    self.is_window_hidden = false;
                    self.focused_window = Some(main_id);
                    self.is_window_focused = true;
                    self.is_window_minimized = false;
                    if let Some(player) = &self.player {
                        player.set_rendering_active(true);
                        self.sync_player_viewport();
                    }
                    activate_kwin_main_window();
                    tasks.push(window::set_visible(main_id, true));
                    tasks.push(window::minimize(main_id, false));
                    tasks.push(window::gain_focus(main_id));
                } else {
                    tasks.push(self.open_main_window());
                }

                if let Some(vid) = video_id_opt {
                    tasks.push(self.update(Message::OpenVideoInNewTab(vid)));
                }
                Task::batch(tasks)
            }

            Message::CopyToClipboard(text) => {
                let text_clone = text.clone();
                tokio::task::spawn_blocking(move || {
                    use std::io::Write;
                    if let Ok(mut child) = std::process::Command::new("wl-copy")
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                    {
                        if let Some(mut stdin) = child.stdin.take() {
                            let _ = stdin.write_all(text_clone.as_bytes());
                        }
                        let _ = child.wait();
                    }
                });
                let toast_text = if text.contains("youtu.be") || text.contains("youtube.com") {
                    "Enlace copiado al portapapeles".to_string()
                } else {
                    "Copiado al portapapeles".to_string()
                };
                self.toast_state = Some(ToastState {
                    icon: ToastIcon::Check,
                    text: toast_text,
                    created_at: std::time::Instant::now(),
                });
                iced::clipboard::write(text)
            }

            Message::CopyShareUrl => {
                if let Some(details) = &self.watch_details {
                    let url = format!("https://youtu.be/{}", details.video_id);
                    return self.update(Message::CopyToClipboard(url));
                }
                Task::none()
            }

            Message::CopyDescription => {
                if let Some(details) = &self.watch_details {
                    let desc = details.description.clone();
                    if !desc.is_empty() {
                        return self.update(Message::CopyToClipboard(desc));
                    }
                }
                Task::none()
            }

            Message::CopyComment(idx) => {
                if let Some(details) = &self.watch_details {
                    if let Some(c) = details.comments.get(idx) {
                        let text = c.text.clone();
                        if !text.is_empty() {
                            return self.update(Message::CopyToClipboard(text));
                        }
                    }
                }
                Task::none()
            }

            Message::ToggleDescription => {
                self.description_expanded = !self.description_expanded;
                if let Some(details) = &self.watch_details {
                    let desc_text = if self.description_expanded || details.description.chars().count() <= 240 {
                        details.description.clone()
                    } else {
                        let truncated: String = details.description.chars().take(240).collect();
                        format!("{truncated}...")
                    };
                    self.description_content = iced::widget::text_editor::Content::with_text(&desc_text);
                }
                Task::none()
            }

            Message::DescriptionAction(action) => {
                match action {
                    iced::widget::text_editor::Action::Scroll { lines } => {
                        return iced::widget::scrollable::scroll_by(
                            iced::widget::scrollable::Id::new("watch_scrollable"),
                            iced::widget::scrollable::AbsoluteOffset {
                                x: 0.0,
                                y: (lines as f32) * 28.0,
                            },
                        );
                    }
                    action => {
                        if !action.is_edit() {
                            self.description_content.perform(action);
                        }
                    }
                }
                Task::none()
            }

            Message::CommentAction(_idx, _action) => {
                Task::none()
            }

            Message::RetryPlayback => {
                self.osd_state.has_playback_error = false;
                self.osd_state.first_frame_rendered = false;
                self.osd_state.is_buffering = false;
                if let Some(details) = self.watch_details.clone() {
                    let vid = details.video_id.clone();
                    let seek_pos = if self.osd_state.current_pos_secs >= 1 {
                        Some(self.osd_state.current_pos_secs * 1000)
                    } else {
                        None
                    };
                    let local_paths = self.sync_local_cache_state(&vid);
                    let progressive_ready = self.progressive_streams.get(&vid).cloned();
                    if let Some((v_file, a_file)) = local_paths {
                        let v_str = format!("file://{}", v_file.to_string_lossy());
                        let a_str = a_file
                            .as_ref()
                            .map(|p| format!("file://{}", p.to_string_lossy()));
                        let _ = self.start_stream_playback(
                            &vid,
                            &v_str,
                            a_str.as_deref(),
                            seek_pos,
                            true,
                            PlaybackSource::LocalFile,
                        );
                    } else if let Some((v_url, a_url)) = progressive_ready {
                        let _ = self.start_stream_playback(
                            &vid,
                            &v_url,
                            a_url.as_deref(),
                            seek_pos,
                            true,
                            PlaybackSource::Progressive,
                        );
                    } else if let Some(player) = &self.player {
                        let stream = details
                            .video_streams
                            .iter()
                            .find(|s| s.codecs.starts_with("avc1") && s.height <= 1080)
                            .or_else(|| details.video_streams.first());
                        if let Some(stream) = stream {
                            let v_uri = stream.playback_uri("v");
                            let a_uri = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang)
                                .map(|s| s.playback_uri("a"));
                            if let Err(e) = player.play_stream_with_seek(&v_uri, a_uri.as_deref(), seek_pos) {
                                eprintln!("[RetryPlayback Error] failed to launch stream: {e}");
                                self.osd_state.has_playback_error = true;
                            }
                        }
                    }
                }
                Task::none()
            }

            Message::ToggleChat => {
                self.chat_collapsed = !self.chat_collapsed;
                Task::none()
            }

            Message::ToggleSubscribe => {
                let target = if matches!(self.current_view, ViewMode::Channel(_)) {
                    self.channel_details.as_mut().map(|c| {
                        let new_state = !c.is_subscribed;
                        c.is_subscribed = new_state;
                        (c.channel_id.clone(), new_state)
                    })
                } else {
                    self.watch_details.as_mut().map(|d| {
                        let mut_d = Arc::make_mut(d);
                        let new_state = !mut_d.is_subscribed;
                        mut_d.is_subscribed = new_state;
                        (mut_d.channel_id.clone(), new_state)
                    })
                };

                if let Some((channel_id, new_state)) = target {
                    if let Some(d) = &mut self.watch_details {
                        if d.channel_id == channel_id {
                            Arc::make_mut(d).is_subscribed = new_state;
                        }
                    }
                    if let Some(c) = &mut self.channel_details {
                        if c.channel_id == channel_id {
                            c.is_subscribed = new_state;
                        }
                    }
                    if !channel_id.is_empty() {
                        let it = self.innertube.clone();
                        return Task::perform(
                            async move {
                                if new_state {
                                    it.subscribe_channel(&channel_id).await.map(|_| true).map_err(|e| e.to_string())
                                } else {
                                    it.unsubscribe_channel(&channel_id).await.map(|_| false).map_err(|e| e.to_string())
                                }
                            },
                            Message::SubscribedResult,
                        );
                    }
                }
                Task::none()
            }

            Message::SubscribedResult(res) => {
                match res {
                    Ok(state) => {
                        if matches!(self.current_view, ViewMode::Channel(_)) {
                            if let Some(c) = &mut self.channel_details {
                                c.is_subscribed = state;
                            }
                        } else if let Some(details) = &mut self.watch_details {
                            Arc::make_mut(details).is_subscribed = state;
                        }
                    }
                    Err(e) => {
                        eprintln!("[Mitub] Error al cambiar suscripcion: {e}");
                        if matches!(self.current_view, ViewMode::Channel(_)) {
                            if let Some(c) = &mut self.channel_details {
                                c.is_subscribed = !c.is_subscribed;
                            }
                        } else if let Some(details) = &mut self.watch_details {
                            let mut_d = Arc::make_mut(details);
                            mut_d.is_subscribed = !mut_d.is_subscribed;
                        }
                    }
                }
                Task::none()
            }

            Message::LikeVideo => {
                if let Some(details) = &mut self.watch_details {
                    let vid_id = details.video_id.clone();
                    let current = details.like_status.clone();
                    let (new_status, action_type) = if current == "LIKE" {
                        ("INDIFFERENT".to_string(), 0)
                    } else {
                        ("LIKE".to_string(), 1)
                    };
                    Arc::make_mut(details).like_status = new_status;
                    let it = self.innertube.clone();
                    return Task::perform(
                        async move {
                            it.invalidate_watch_cache(&vid_id).await;
                            if action_type == 0 {
                                it.remove_like_video(&vid_id).await.map(|_| "INDIFFERENT".to_string()).map_err(|e| e.to_string())
                            } else {
                                it.like_video(&vid_id).await.map(|_| "LIKE".to_string()).map_err(|e| e.to_string())
                            }
                        },
                        Message::LikeStatusResult,
                    );
                }
                Task::none()
            }

            Message::DislikeVideo => {
                if let Some(details) = &mut self.watch_details {
                    let vid_id = details.video_id.clone();
                    let current = details.like_status.clone();
                    let (new_status, action_type) = if current == "DISLIKE" {
                        ("INDIFFERENT".to_string(), 0)
                    } else {
                        ("DISLIKE".to_string(), 2)
                    };
                    Arc::make_mut(details).like_status = new_status;
                    let it = self.innertube.clone();
                    return Task::perform(
                        async move {
                            it.invalidate_watch_cache(&vid_id).await;
                            if action_type == 0 {
                                it.remove_like_video(&vid_id).await.map(|_| "INDIFFERENT".to_string()).map_err(|e| e.to_string())
                            } else {
                                it.dislike_video(&vid_id).await.map(|_| "DISLIKE".to_string()).map_err(|e| e.to_string())
                            }
                        },
                        Message::LikeStatusResult,
                    );
                }
                Task::none()
            }

            Message::LikeStatusResult(res) => {
                match res {
                    Ok(st) => {
                        if let Some(details) = &mut self.watch_details {
                            Arc::make_mut(details).like_status = st;
                        }
                    }
                    Err(e) => {
                        eprintln!("[Mitub] Error al cambiar estado de like: {e}");
                    }
                }
                Task::none()
            }

            Message::OpenVideoInNewTab(video_id) => {
                if let Some(pos) = self.tabs.iter().position(|t| t.video_id == video_id) {
                    self.tab_shake_anim = Some((pos, std::time::Instant::now()));
                    let target_scroll = self.tab_scroll_target(pos);
                    self.tabs_scroll_x = target_scroll;
                    return iced::widget::scrollable::scroll_to(
                        iced::widget::scrollable::Id::new("tabs_scrollable"),
                        iced::widget::scrollable::AbsoluteOffset { x: target_scroll, y: 0.0 },
                    );
                }
                let matched_card = self.home_videos.iter()
                    .find(|v| v.video_id == video_id)
                    .or_else(|| {
                        self.watch_details.as_ref().and_then(|d| {
                            d.recommended_videos.iter().find(|v| v.video_id == video_id)
                        })
                    })
                    .or_else(|| {
                        self.channel_details.as_ref().and_then(|ch| {
                            ch.tabs.iter().flat_map(|t| t.videos.iter()).find(|v| v.video_id == video_id)
                        })
                    });

                let is_live_video = matched_card.as_ref().map(|c| c.is_live).unwrap_or(false);

                let title = matched_card
                    .map(|v| v.title.clone())
                    .unwrap_or_else(|| "Video".to_string());

                let chan = matched_card
                    .map(|v| v.channel_name.clone())
                    .unwrap_or_default();

                let thumb_url = matched_card
                    .map(|v| v.thumbnail_url.clone())
                    .unwrap_or_default();

                let new_idx = self.tabs.len();
                self.tabs.push(ui::VideoTab {
                    video_id: video_id.clone(),
                    title,
                    channel_name: chan,
                    saved_pos_ms: 0,
                    thumbnail_url: thumb_url,
                });
                self.tab_opened_anim = Some((new_idx, std::time::Instant::now()));
                self.save_session();
                let target_x = self.tab_scroll_target(new_idx);
                self.tabs_scroll_x = target_x;
                let scroll_task = iced::widget::scrollable::scroll_to(
                    iced::widget::scrollable::Id::new("tabs_scrollable"),
                    iced::widget::scrollable::AbsoluteOffset { x: target_x, y: 0.0 },
                );
                let it = self.innertube.clone();
                let prefetch_vid = video_id.clone();
                let prefetch_task = Task::perform(
                    async move { it.get_watch_details(&prefetch_vid).await.map_err(|e| e.to_string()) },
                    Message::WatchDetailsLoadedPassive,
                );

                if self.config.full_buffer_tabs && !is_live_video {
                    Task::batch([self.update(Message::TriggerFullBuffer(video_id)), scroll_task, prefetch_task])
                } else {
                    Task::batch([scroll_task, prefetch_task])
                }
            }

            Message::SelectTab(idx) => {
                if let Some(drag) = &self.tab_drag {
                    if drag.has_moved {
                        return Task::none();
                    }
                }
                if idx < self.tabs.len() {
                    if let Some(cur_idx) = self.active_tab_idx {
                        if cur_idx == idx {
                            if let ViewMode::Watch(ref cur_vid) = self.current_view {
                                if cur_vid == &self.tabs[idx].video_id {
                                    if self.pip_window_id.is_some() {
                                        return self.update(Message::ClosePip);
                                    }
                                    return Task::none();
                                }
                            }
                        }
                    }

                    // Guardar posición de reproducción y snapshot del frame de la pestaña actual si estaba activa
                    self.snapshot_current_playing_frame();
                    if let Some(details) = &self.watch_details {
                        if !details.video_streams.is_empty() {
                            self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                        }
                    }
                    if let (Some(cur_idx), Some(player)) = (self.active_tab_idx, &self.player) {
                        if cur_idx < self.tabs.len()
                            && player.is_first_frame_rendered()
                            && self.playing_video_id.as_deref() == Some(self.tabs[cur_idx].video_id.as_str())
                        {
                            let pos = player.get_position_ms();
                            let dur = player.get_duration_ms();
                            if pos > 1000 && (dur == 0 || pos + 5000 < dur) {
                                self.tabs[cur_idx].saved_pos_ms = pos;
                                self.config
                                    .saved_positions
                                    .insert(self.tabs[cur_idx].video_id.clone(), pos);
                            }
                        }
                    }

                    self.active_tab_idx = Some(idx);
                    self.save_session();
                    let vid = self.tabs[idx].video_id.clone();
                    if self
                        .pending_progressive_playback
                        .as_ref()
                        .map(|p| p.video_id != vid)
                        .unwrap_or(false)
                    {
                        self.pending_progressive_playback = None;
                    }
                    if vid.is_empty() {
                        set_active_download_video(None);
                        self.current_view = ViewMode::Home;
                        self.search_query.clear();
                        self.search_input_focused = true;
                        self.show_suggestions = false;
                        self.sync_player_viewport();
                        let focus_task = iced::widget::text_input::focus(iced::widget::text_input::Id::new("main_search_input"));
                        let scroll_top = self.reset_home_scroll_task();
                        return Task::batch([focus_task, scroll_top]);
                    } else {
                        set_active_download_video(Some(&vid));
                        // Si es el video que ya está reproduciéndose (ej. en background o PiP), retornar fluidamente
                        if self.playing_video_id.as_deref() == Some(vid.as_str()) {
                            let scroll_reset_task = self.reset_watch_scroll_task();
                            if self.pip_window_id.is_some() {
                                return Task::batch([self.update(Message::ClosePip), scroll_reset_task]);
                            } else {
                                self.previous_view = self.current_view.clone();
                                self.current_view = ViewMode::Watch(vid.clone());
                                if let Some(cached) = self.tab_details_cache.get(&vid).cloned() {
                                    let thumb_task = self.ensure_watch_thumbnails_queued(&cached);
                                    self.watch_details = Some(cached);
                                    self.sync_player_viewport();
                                    return Task::batch([scroll_reset_task, thumb_task]);
                                }
                                self.sync_player_viewport();
                                return scroll_reset_task;
                            }
                        } else if let Some(cached) = self.tab_details_cache.get(&vid).cloned() {
                            // Video en caché: restaurar de forma 100% síncrona en el mismo frame (0ms)
                            self.previous_view = self.current_view.clone();
                            self.current_view = ViewMode::Watch(vid.clone());
                            self.show_suggestions = false;
                            let scroll_reset_task = self.reset_watch_scroll_task();
                            self.active_subtitles.clear();

                            let desc_text = if self.description_expanded || cached.description.chars().count() <= 240 {
                                cached.description.clone()
                            } else {
                                let truncated: String = cached.description.chars().take(240).collect();
                                format!("{truncated}...")
                            };
                            self.description_content = iced::widget::text_editor::Content::with_text(&desc_text);

                            let best_stream = select_best_stream(&cached.video_streams, &self.config);
                            if let Some(stream) = best_stream {
                                let codec_tag = if stream.codecs.starts_with("av01") {
                                    "AV1"
                                } else if stream.codecs.starts_with("vp9") || stream.codecs.starts_with("vp09") {
                                    "VP9"
                                } else {
                                    "H264"
                                };
                                self.inactive_tab_osd_state.selected_quality_itag = stream.itag;
                                self.inactive_tab_osd_state.selected_quality_label = format!("{} ({})", stream.quality_label, codec_tag);
                                if stream.approx_duration_ms > 0 {
                                    self.inactive_tab_osd_state.duration_secs = stream.approx_duration_ms / 1000;
                                }
                            }
                            self.inactive_tab_osd_state.current_pos_secs = self.tabs[idx].saved_pos_ms / 1000;
                            self.inactive_tab_osd_state.volume = self.osd_state.volume;
                            self.inactive_tab_osd_state.is_playing = false;
                            self.inactive_tab_osd_state.first_frame_rendered = false;
                            self.inactive_tab_osd_state.is_buffering = false;
                            self.inactive_tab_osd_state.has_playback_error = false;

                            let disk_cached = self.sync_local_cache_state(&vid).is_some();
                            let is_completed_buf = disk_cached
                                || self.buffer_downloads.get(&vid).map(|s| s.is_complete).unwrap_or(false);
                            self.inactive_tab_osd_state.is_fully_buffered = is_completed_buf;
                            let cached_is_live = cached.is_live;

                            let thumb_task = self.ensure_watch_thumbnails_queued(&cached);
                            self.watch_details = Some(cached);
                            self.sync_player_viewport();
                            let mut tasks = vec![scroll_reset_task, thumb_task];
                            if self.config.full_buffer_tabs && !cached_is_live && !is_completed_buf {
                                tasks.push(self.update(Message::TriggerFullBuffer(vid.clone())));
                            }
                            return Task::batch(tasks);
                        } else {
                            // Video diferente: NO poner pausa al anterior ni reproducir automáticamente este,
                            // ni abrir ventana PiP forzada al cambiar de pestañas.
                            self.previous_view = self.current_view.clone();
                            self.current_view = ViewMode::Watch(vid.clone());
                            self.show_suggestions = false;
                            let scroll_reset_task = self.reset_watch_scroll_task();
                            self.active_subtitles.clear();

                            // Restaurar o preparar detalles para esta pestaña pasivamente
                            let tab_info = self.tabs[idx].clone();
                            let existing_recs = self
                                .cached_home_feed
                                .iter()
                                .take(10)
                                .cloned()
                                .collect();

                            self.inactive_tab_osd_state.is_playing = false;
                            self.inactive_tab_osd_state.first_frame_rendered = false;
                            self.inactive_tab_osd_state.is_buffering = false;
                            self.inactive_tab_osd_state.has_playback_error = false;
                            self.inactive_tab_osd_state.current_pos_secs = tab_info.saved_pos_ms / 1000;
                            self.inactive_tab_osd_state.volume = self.osd_state.volume;

                            self.watch_details = Some(Arc::new(WatchDetails {
                                video_id: vid.clone(),
                                title: tab_info.title.clone(),
                                channel_name: tab_info.channel_name.clone(),
                                channel_id: String::new(),
                                channel_avatar: String::new(),
                                subscriber_count: String::new(),
                                likes_str: String::new(),
                                dislikes_str: String::new(),
                                description: String::new(),
                                published_date: String::new(),
                                views_str: String::new(),
                                is_live: false,
                                is_subscribed: false,
                                like_status: "INDIFFERENT".to_string(),
                                live_chat_continuation: None,
                                recommended_videos: existing_recs,
                                comments: Vec::new(),
                comments_continuation: None,
                                video_streams: Vec::new(),
                                audio_streams: Vec::new(),
                                caption_tracks: Vec::new(),
                                chapters: Vec::new(),
                                parsed_desc_urls: Vec::new(),
                                parsed_desc_timestamps: Vec::new(),
                                videostats_playback_url: None,
                                is_members_only: false,
                                playability_error: None,
                            }));

                            let mut tasks = vec![scroll_reset_task];
                            if !tab_info.thumbnail_url.is_empty() {
                                if let Some(tt) = self.queue_thumbnail_download(&tab_info.thumbnail_url) {
                                    tasks.push(tt);
                                }
                            }
                            if let Some(tt) = self.queue_thumbnail_download(&format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", vid)) {
                                tasks.push(tt);
                            }

                            let it = self.innertube.clone();
                            let fetch_vid = vid.clone();
                            let fetch_task = Task::perform(
                                async move {
                                    it.get_watch_details(&fetch_vid).await.map_err(|e| e.to_string())
                                },
                                Message::WatchDetailsLoadedPassive,
                            );
                            tasks.push(fetch_task);

                            let disk_cached = self.sync_local_cache_state(&vid).is_some();
                            self.inactive_tab_osd_state.is_fully_buffered = disk_cached;
                            let is_live_tab = self
                                .home_videos
                                .iter()
                                .find(|v| v.video_id == vid)
                                .map(|v| v.is_live)
                                .unwrap_or(false);
                            if self.config.full_buffer_tabs
                                && !is_live_tab
                                && !disk_cached
                            {
                                tasks.push(self.update(Message::TriggerFullBuffer(vid.clone())));
                            }

                            self.sync_player_viewport();
                            return Task::batch(tasks);
                        }
                    }
                }
                Task::none()
            }

            Message::ScrollTabsLeft => {
                let step = if self.tabs_viewport_width > 1.0 {
                    (self.tabs_viewport_width * 0.78).clamp(180.0, 520.0)
                } else {
                    260.0
                };
                let delta = step.min(self.tabs_scroll_x.max(0.0));
                if delta <= 0.0 {
                    return Task::none();
                }
                self.tabs_scroll_x = (self.tabs_scroll_x - delta).max(0.0);
                iced::widget::scrollable::scroll_by(
                    iced::widget::scrollable::Id::new("tabs_scrollable"),
                    iced::widget::scrollable::AbsoluteOffset { x: -delta, y: 0.0 },
                )
            }

            Message::ScrollTabsRight => {
                let step = if self.tabs_viewport_width > 1.0 {
                    (self.tabs_viewport_width * 0.78).clamp(180.0, 520.0)
                } else {
                    260.0
                };
                self.tabs_scroll_x += step;
                iced::widget::scrollable::scroll_by(
                    iced::widget::scrollable::Id::new("tabs_scrollable"),
                    iced::widget::scrollable::AbsoluteOffset { x: step, y: 0.0 },
                )
            }

            Message::RestoreClosedTab => {
                if let Some(tab) = self.closed_tabs_history.pop_back() {
                    let new_idx = self.tabs.len();
                    let vid = tab.video_id.clone();
                    self.tabs.push(tab);
                    self.active_tab_idx = Some(new_idx);
                    self.tab_opened_anim = Some((new_idx, std::time::Instant::now()));
                    self.save_session();

                    let target_x = self.tab_scroll_target(new_idx);
                    self.tabs_scroll_x = target_x;
                    let scroll_task = iced::widget::scrollable::scroll_to(
                        iced::widget::scrollable::Id::new("tabs_scrollable"),
                        iced::widget::scrollable::AbsoluteOffset { x: target_x, y: 0.0 },
                    );

                    if !vid.is_empty() {
                        return Task::batch([self.update(Message::OpenVideo(vid)), scroll_task]);
                    } else {
                        return Task::batch([self.update(Message::GoHome), scroll_task]);
                    }
                }
                Task::none()
            }

            Message::OpenEmptyTab => {
                let new_tab = ui::VideoTab {
                    video_id: String::new(),
                    title: "Nueva pestaña".to_string(),
                    channel_name: String::new(),
                    saved_pos_ms: 0,
                    thumbnail_url: String::new(),
                };
                self.tabs.push(new_tab);
                let new_idx = self.tabs.len() - 1;
                self.active_tab_idx = Some(new_idx);
                self.tab_opened_anim = Some((new_idx, std::time::Instant::now()));
                self.save_session();

                self.current_view = ViewMode::Home;
                self.search_query.clear();
                self.search_input_focused = true;
                self.search_hover_exit_at = None;
                self.trigger_search_anim(300.0);
                self.show_suggestions = false;
                self.sync_player_viewport();

                let focus_task = iced::widget::text_input::focus(iced::widget::text_input::Id::new("main_search_input"));
                let target_x = self.tab_scroll_target(new_idx);
                self.tabs_scroll_x = target_x;
                let scroll_task = iced::widget::scrollable::scroll_to(
                    iced::widget::scrollable::Id::new("tabs_scrollable"),
                    iced::widget::scrollable::AbsoluteOffset { x: target_x, y: 0.0 },
                );
                return Task::batch([focus_task, scroll_task]);
            }

            Message::WindowMaximized(is_max) => {
                self.is_maximized = is_max;
                Task::none()
            }

            Message::WindowMinimizedStatus(is_min) => {
                self.is_window_minimized = is_min;
                self.sync_player_viewport();
                Task::none()
            }

            Message::CloseTab(idx) => {
                if idx < self.tabs.len() {
                    self.tabs_max_scroll_x = 0.0;
                    if let Some(drag) = &self.tab_drag {
                        if drag.tab_idx == idx {
                            self.tab_drag = None;
                        }
                    }
                    let removed = self.tabs.remove(idx);
                    if self.playing_video_id.as_deref() == Some(removed.video_id.as_str()) {
                        self.finish_active_watch_session();
                        if let Some(player) = &self.player {
                            player.stop();
                        }
                        self.playing_video_id = None;
                        self.video_started_at = None;
                        self.osd_state.is_playing = false;
                        self.power_manager.set_screensaver_inhibit(false);
                    }
                    // Prune cached frames, details, and posters if video is no longer open in any tab
                    let vid = &removed.video_id;
                    let is_still_in_open_tabs = self.tabs.iter().any(|t| &t.video_id == vid);
                    if !is_still_in_open_tabs {
                        self.tab_details_cache.remove(vid);
                        self.tab_cached_frames.remove(vid);
                        self.blurred_posters.remove(vid);
                        self.last_snapshot_frame_ids.remove(vid);
                    }
                    if self.tab_details_cache.len() > self.tabs.len() + 8 {
                        let open_vids: std::collections::HashSet<&str> =
                            self.tabs.iter().map(|t| t.video_id.as_str()).collect();
                        self.tab_details_cache.retain(|k, _| open_vids.contains(k.as_str()));
                    }

                    // Remember up to 5 recently closed tabs
                    if self.closed_tabs_history.len() >= 5 {
                        self.closed_tabs_history.pop_front();
                    }
                    self.closed_tabs_history.push_back(removed);

                    if self.hovered_tab.map(|(i, _)| i == idx).unwrap_or(false) {
                        self.hovered_tab = None;
                    }

                    if self.tabs.is_empty() {
                        self.active_tab_idx = None;
                        self.save_session();
                        return self.update(Message::GoHome);
                    } else if let Some(active) = self.active_tab_idx {
                        if active == idx {
                            let new_idx = idx.min(self.tabs.len() - 1);
                            self.save_session();
                            return self.update(Message::SelectTab(new_idx));
                        } else if active > idx {
                            self.active_tab_idx = Some(active - 1);
                        }
                    }
                    self.save_session();
                    crate::power_manager::trim_process_memory();
                }
                Task::none()
            }

            Message::TabHoverChanged(idx, is_enter) => {
                if is_enter {
                    if self.hovered_tab.map(|(i, _)| i != idx).unwrap_or(true) {
                        self.hovered_tab = Some((idx, std::time::Instant::now()));
                    }
                } else {
                    if self.hovered_tab.map(|(i, _)| i == idx).unwrap_or(false) {
                        self.hovered_tab = None;
                    }
                }
                Task::none()
            }

            Message::ToggleLoginModal => {
                self.show_auth_modal = !self.show_auth_modal;
                if self.show_auth_modal {
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(crate::cache_manager::get_cache_size_bytes)
                                .await
                                .unwrap_or(0)
                        },
                        Message::CacheSizeRefreshed,
                    )
                } else {
                    Task::none()
                }
            }

            Message::SelectSettingsCategory(cat) => {
                self.selected_settings_tab = cat;
                Task::none()
            }

            Message::CookieInputChanged(raw) => {
                self.auth_cookie_input = raw;
                Task::none()
            }

            Message::SaveRawCookie => {
                let session = AuthSession::from_raw_cookie_header(&self.auth_cookie_input);
                if session.is_authenticated() {
                    self.session_expired = false;
                    self.auth_status = "[OK] Autenticado con exito".to_string();
                    self.innertube.set_session(session);
                    self.show_auth_modal = false;
                    let it = self.innertube.clone();
                    let profile_task = Task::perform(
                        async move { it.get_user_profile().await },
                        |(url, name)| Message::UserProfileLoaded(url, name),
                    );
                    return Task::batch([self.update(Message::ReloadFeed), profile_task]);
                } else {
                    self.auth_status = "[Error] No se detecto SAPISID o cookies validas".to_string();
                }
                Task::none()
            }

            Message::OpenBrowserLogin => {
                self.auth_status = "Abriendo ventana de inicio de sesión de Google... Iniciá sesión para sincronizar automáticamente.".to_string();
                Task::perform(
                    AuthSession::interactive_browser_login(),
                    Message::FirefoxCookiesImported,
                )
            }

            Message::SyncBrowserSession => {
                self.auth_status = "Detectando y sincronizando sesión desde tu navegador...".to_string();
                Task::perform(
                    async move {
                        let firefox = tokio::task::spawn_blocking(AuthSession::from_firefox)
                            .await
                            .ok()
                            .and_then(|res| res.ok());
                        let chrome = tokio::task::spawn_blocking(AuthSession::from_chrome)
                            .await
                            .ok()
                            .and_then(|res| res.ok());

                        // Prefer a session that YouTube confirms as active.
                        if let Some(session) = &firefox {
                            if session.verify_active_session().await {
                                return Ok(session.clone());
                            }
                        }
                        if let Some(session) = &chrome {
                            if session.verify_active_session().await {
                                return Ok(session.clone());
                            }
                        }

                        // Fall back to accepting extracted cookies even if the
                        // verification endpoint was unreachable/rate-limited.
                        if let Some(session) = firefox {
                            if session.is_authenticated() {
                                return Ok(session);
                            }
                        }
                        if let Some(session) = chrome {
                            if session.is_authenticated() {
                                return Ok(session);
                            }
                        }

                        Err("No se detectó ninguna sesión activa de YouTube en Firefox ni Chrome/Chromium. Inicia sesión primero con el botón de arriba.".to_string())
                    },
                    Message::FirefoxCookiesImported,
                )
            }

            Message::ToggleAccountSwitcher => {
                // Always use the account menu (like Google). Even when the
                // active account has no session, the menu is the entry point
                // for logging in or picking another account.
                self.accounts_manifest = crate::accounts::manifest();
                self.logged_in_accounts = self
                    .accounts_manifest
                    .accounts
                    .iter()
                    .filter(|account| crate::accounts::has_saved_session(&account.id))
                    .map(|account| account.id.clone())
                    .collect();
                self.show_account_switcher = !self.show_account_switcher;
                self.show_auth_modal = false;
                if self.show_account_switcher {
                    return self.account_avatar_tasks();
                }
                Task::none()
            }

            Message::AccountAvatarLoaded(url, handle) => {
                self.account_avatar_handles.insert(url, handle);
                Task::none()
            }

            Message::OpenSettings => {
                self.open_settings_modal(self.selected_settings_tab)
            }

            Message::OpenLogin => {
                self.show_account_switcher = false;
                self.update(Message::OpenBrowserLogin)
            }

            Message::CloseSettings => {
                self.show_auth_modal = false;
                Task::none()
            }

            Message::RequestDeleteAccount(id) => {
                let name = self
                    .accounts_manifest
                    .accounts
                    .iter()
                    .find(|account| account.id == id)
                    .map(|account| account.name.clone())
                    .unwrap_or_else(|| "esta cuenta".to_string());
                self.pending_account_delete = Some((id, name));
                self.show_account_switcher = false;
                Task::none()
            }

            Message::CancelDeleteAccount => {
                self.pending_account_delete = None;
                self.show_account_switcher = true;
                Task::none()
            }

            Message::ConfirmDeleteAccount => {
                let Some((id, _name)) = self.pending_account_delete.take() else {
                    return Task::none();
                };
                let was_active = id == crate::accounts::active_id();
                if was_active {
                    let next = crate::accounts::delete_account(&id);
                    let needs_login = next
                        .as_deref()
                        .map(|next| !crate::accounts::has_saved_session(next))
                        .unwrap_or(true);
                    self.restart_for_account_with_toast(
                        needs_login,
                        Some("Cuenta eliminada"),
                    )
                } else {
                    crate::accounts::delete_account(&id);
                    self.accounts_manifest = crate::accounts::manifest();
                    self.logged_in_accounts.remove(&id);
                    self.show_account_switcher = true;
                    Task::none()
                }
            }

            Message::SwitchAccount(id) => {
                let is_active = id == crate::accounts::active_id();
                if is_active {
                    self.show_account_switcher = false;
                    let has_session = crate::accounts::has_saved_session(&id);
                    if has_session {
                        return Task::none();
                    }
                    return self.open_settings_modal(ui::SettingsCategory::Account);
                }
                let target_has_session = crate::accounts::has_saved_session(&id);
                self.save_session();
                self.config.save();
                if let Ok(session) = self.auth_session.try_read() {
                    let _ = session.save_to_disk();
                }
                crate::accounts::set_active(&id);
                // A logged-out profile lands directly on the login screen.
                self.restart_for_account(!target_has_session)
            }

            Message::AddAccount => {
                self.save_session();
                self.config.save();
                if let Ok(session) = self.auth_session.try_read() {
                    let _ = session.save_to_disk();
                }
                let count = crate::accounts::manifest().accounts.len() + 1;
                crate::accounts::create_account(&format!("Cuenta {count}"));
                self.restart_for_account(true)
            }

            Message::LogoutAccount => {
                self.save_session();
                crate::accounts::clear_active_session();
                self.config.cached_user_name = None;
                self.config.cached_avatar_url = None;
                self.config.save();
                self.restart_for_account(true)
            }

            Message::AuthValidated(valid) => {
                if valid {
                    self.session_expired = false;
                    self.auth_status = "[OK] Sesion activa de YouTube".to_string();
                    return Task::none();
                }
                let still_authed = self
                    .auth_session
                    .try_read()
                    .map(|s| s.is_authenticated())
                    .unwrap_or(false);
                if still_authed {
                    return self.update(Message::SessionExpired);
                }
                Task::none()
            }

            Message::SessionExpired => {
                let _ = AuthSession::clear_from_disk();
                let guest_session = AuthSession::default();
                self.innertube.set_session(guest_session);
                self.session_expired = true;
                self.auth_status =
                    "Sesión expirada. Iniciá sesión desde tu perfil (arriba a la derecha)."
                        .to_string();
                self.user_display_name = None;
                self.user_avatar_handle = None;
                self.user_avatar_url = None;
                self.config.cached_user_name = None;
                self.config.cached_avatar_url = None;
                self.config.save_async();
                self.cached_subscriptions.clear();
                self.cached_history.clear();
                self.subscribed_channels.clear();
                self.stop_hover_preview();
                self.subscriptions_loaded_at = None;
                self.history_loaded_at = None;
                self.profile_hovered = false;
                self.profile_anim = None;
                self.toast_state = Some(ToastState {
                    icon: ToastIcon::None,
                    text: "Tu sesión de YouTube expiró. Iniciá sesión desde el icono de perfil (arriba a la derecha).".to_string(),
                    created_at: std::time::Instant::now(),
                });
                Task::none()
            }

            Message::ImportFirefoxCookies => {
                self.auth_status = "Importando sesión de Firefox...".to_string();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(AuthSession::from_firefox)
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|res| res.map_err(|e| e.to_string()))
                    },
                    Message::FirefoxCookiesImported,
                )
            }

            Message::FirefoxCookiesImported(res) => {
                match res {
                    Ok(session) => {
                        self.session_expired = false;
                        self.auth_status = "[OK] Sesión importada desde Firefox exitosamente".to_string();
                        self.innertube.set_session(session);
                        self.show_auth_modal = false;
                        let it = self.innertube.clone();
                        let profile_task = Task::perform(
                            async move { it.get_user_profile().await },
                            |(url, name)| Message::UserProfileLoaded(url, name),
                        );
                        let it_subs = self.innertube.clone();
                        let subs_task = if self.config.show_subscriptions_sidebar {
                            Task::perform(
                                async move { it_subs.get_subscribed_channels().await },
                                Message::SubscribedChannelsLoaded,
                            )
                        } else {
                            Task::none()
                        };
                        return Task::batch([self.update(Message::ReloadFeed), profile_task, subs_task]);
                    }
                    Err(e) => {
                        self.auth_status = format!("Error al leer Firefox: {e}");
                    }
                }
                Task::none()
            }

            Message::ImportChromeCookies => {
                self.auth_status = "Importando sesión de Chrome / Chromium...".to_string();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(AuthSession::from_chrome)
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|res| res.map_err(|e| e.to_string()))
                    },
                    Message::ChromeCookiesImported,
                )
            }

            Message::ChromeCookiesImported(res) => {
                match res {
                    Ok(session) => {
                        self.session_expired = false;
                        self.auth_status = "[OK] Sesión importada desde Chrome exitosamente".to_string();
                        self.innertube.set_session(session);
                        self.show_auth_modal = false;
                        let it = self.innertube.clone();
                        let profile_task = Task::perform(
                            async move { it.get_user_profile().await },
                            |(url, name)| Message::UserProfileLoaded(url, name),
                        );
                        let it_subs = self.innertube.clone();
                        let subs_task = if self.config.show_subscriptions_sidebar {
                            Task::perform(
                                async move { it_subs.get_subscribed_channels().await },
                                Message::SubscribedChannelsLoaded,
                            )
                        } else {
                            Task::none()
                        };
                        return Task::batch([self.update(Message::ReloadFeed), profile_task, subs_task]);
                    }
                    Err(e) => {
                        self.auth_status = format!("Error al importar Chrome: {e}");
                    }
                }
                Task::none()
            }

            Message::Logout => {
                let _ = AuthSession::clear_from_disk();
                let guest_session = AuthSession::default();
                self.innertube.set_session(guest_session);
                self.auth_status = "Sesión cerrada. Modo invitado.".to_string();
                self.user_display_name = None;
                self.user_avatar_handle = None;
                self.user_avatar_url = None;
                self.config.cached_user_name = None;
                self.config.cached_avatar_url = None;
                self.config.save_async();
                self.cached_subscriptions.clear();
                self.cached_history.clear();
                self.subscribed_channels.clear();
                self.stop_hover_preview();
                self.subscriptions_loaded_at = None;
                self.history_loaded_at = None;
                self.profile_hovered = false;
                self.profile_anim = None;
                self.toast_state = Some(ToastState {
                    icon: ToastIcon::Check,
                    text: "Sesión cerrada exitosamente".to_string(),
                    created_at: std::time::Instant::now(),
                });
                return self.update(Message::ReloadFeed);
            }

            Message::ReloadFeed => {
                self.trigger_blur_loading();
                match self.current_view.clone() {
                    ViewMode::Subscriptions => {
                        self.subscriptions_loaded_at = None;
                        return self.update(Message::OpenSubscriptions);
                    }
                    ViewMode::History => {
                        self.history_loaded_at = None;
                        return self.update(Message::OpenHistory);
                    }
                    ViewMode::Downloads => return self.update(Message::OpenDownloads),
                    ViewMode::Playlists => return self.update(Message::OpenPlaylists),
                    ViewMode::Channel(cid) => return self.update(Message::OpenChannel(cid)),
                    ViewMode::Watch(vid) => return self.update(Message::OpenVideo(vid)),
                    _ => {
                        let it = self.innertube.clone();
                        Task::perform(
                            async move { it.get_home_feed().await.map_err(|e| e.to_string()) },
                            Message::HomeFeedLoaded,
                        )
                    }
                }
            }

            Message::EventOccurred(event, win_id) => {
                match event {
                    iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                        let prev_pos = self.last_cursor_pos;
                        self.last_cursor_pos = Some(position);
                        let dx = prev_pos.map(|p| (p.x - position.x).abs()).unwrap_or(100.0);
                        let dy = prev_pos.map(|p| (p.y - position.y).abs()).unwrap_or(100.0);
                        let significant_move = dx >= 2.0 || dy >= 2.0;

                        if Some(win_id) == self.main_window_id {
                            if let Some((_, start_pos)) = self.header_drag_pending {
                                let dist = (position.x - start_pos.x).hypot(position.y - start_pos.y);
                                if dist >= 4.0 {
                                    self.header_drag_pending = None;
                                    if let Some(main_id) = self.main_window_id {
                                        if self.is_maximized {
                                            self.is_maximized = false;
                                            save_window_state(self.window_size.0, self.window_size.1, false);
                                            let unmax_task = window::maximize(main_id, false);
                                            let drag_task = window::drag(main_id);
                                            return Task::batch([unmax_task, drag_task]);
                                        } else {
                                            return window::drag(main_id);
                                        }
                                    }
                                }
                            }

                            if let Some(drag) = &mut self.tab_drag {
                                drag.current_x = position.x;
                                let delta_x = drag.current_x - drag.start_x;
                                if delta_x.abs() > 6.0 {
                                    drag.has_moved = true;
                                }
                                if delta_x > 45.0 && drag.tab_idx + 1 < self.tabs.len() {
                                    let next_idx = drag.tab_idx + 1;
                                    self.tabs.swap(drag.tab_idx, next_idx);
                                    drag.tab_idx = next_idx;
                                    drag.start_x = position.x;
                                    self.active_tab_idx = Some(next_idx);
                                } else if delta_x < -45.0 && drag.tab_idx > 0 {
                                    let prev_idx = drag.tab_idx - 1;
                                    self.tabs.swap(drag.tab_idx, prev_idx);
                                    drag.tab_idx = prev_idx;
                                    drag.start_x = position.x;
                                    self.active_tab_idx = Some(prev_idx);
                                }
                            }
                        }

                        if Some(win_id) == self.pip_window_id {
                            self.pip_cursor_hovered = true;
                            self.pip_cursor_pos = Some(position);
                            if significant_move {
                                self.osd_state.on_mouse_move();
                            }

                            let (pip_w, pip_h) = self.pip_window_size;
                            let pad_x = 10.0;
                            let seek_w = (pip_w - 20.0).max(1.0);
                            let seek_y_min = pip_h - 62.0;
                            let seek_y_max = pip_h - 30.0;
                            let in_seek_x = position.x >= pad_x && position.x <= pad_x + seek_w;
                            let in_seek_y = position.y >= seek_y_min && position.y <= seek_y_max;

                            let effective_dur = if self.osd_state.duration_secs > 0 {
                                self.osd_state.duration_secs
                            } else {
                                self.pip_watch_details
                                    .as_ref()
                                    .or(self.watch_details.as_ref())
                                    .and_then(|d| d.video_streams.first())
                                    .map(|s| s.approx_duration_ms / 1000)
                                    .unwrap_or(1)
                                    .max(1)
                            };

                            if (in_seek_x && in_seek_y) || self.is_seeking_drag {
                                let rel_x = (position.x - pad_x) / seek_w;
                                let ratio = rel_x.clamp(0.0, 1.0);
                                self.osd_state.hover_seek_ratio = Some(ratio);

                                if self.is_seeking_drag {
                                    let target_secs = (ratio * effective_dur as f32) as u64;
                                    self.osd_state.current_pos_secs = target_secs;
                                    if let Some(player) = &self.player {
                                        player.seek_ms(target_secs * 1000);
                                    }
                                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(500));
                                }
                            } else {
                                self.osd_state.hover_seek_ratio = None;
                            }
                        } else if matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen) {
                            // Calculate exact video player geometry: only awaken OSD controls if cursor is within player bounds
                            let (win_w, win_h) = self.window_size;
                            let (px, py, pw, ph) = if self.is_fullscreen {
                                (0.0, 0.0, win_w, win_h)
                            } else {
                                self.get_windowed_player_rect()
                            };

                            let in_player = position.x >= px && position.x <= px + pw && position.y >= py && position.y <= py + ph;

                            if in_player && significant_move {
                                let was_visible = self.osd_state.is_visible;
                                self.osd_state.on_mouse_move();
                                if self.is_fullscreen && !was_visible {
                                    self.sync_player_viewport();
                                }
                            }

                            let pad_x = px + 12.0;
                            let seek_w = (pw - 24.0).max(1.0);
                            let player_bottom = py + ph;
                            let seek_y_min = player_bottom - 80.0;
                            let seek_y_max = player_bottom - 34.0;
                            let in_seek_x = position.x >= pad_x && position.x <= pad_x + seek_w;
                            let in_seek_y = position.y >= seek_y_min && position.y <= seek_y_max;

                            let effective_dur = if self.osd_state.duration_secs > 0 {
                                self.osd_state.duration_secs
                            } else {
                                self.watch_details
                                    .as_ref()
                                    .and_then(|d| d.video_streams.first())
                                    .map(|s| s.approx_duration_ms / 1000)
                                    .unwrap_or(1)
                                    .max(1)
                            };

                            if (in_seek_x && in_seek_y) || self.is_seeking_drag {
                                let rel_x = (position.x - pad_x) / seek_w;
                                let ratio = rel_x.clamp(0.0, 1.0);
                                self.osd_state.hover_seek_ratio = Some(ratio);

                                if self.is_seeking_drag {
                                    let target_secs = (ratio * effective_dur as f32) as u64;
                                    self.osd_state.current_pos_secs = target_secs;
                                    if let Some(player) = &self.player {
                                        player.seek_ms(target_secs * 1000);
                                    }
                                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(500));
                                }
                            } else {
                                self.osd_state.hover_seek_ratio = None;
                            }
                        }
                        return self.update_fullscreen_cursor_visibility();
                    }
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)) => {
                        let is_pip = Some(win_id) == self.pip_window_id;
                        if is_pip {
                            self.search_input_focused = false;
                            self.focused_window = Some(win_id);
                            self.is_window_focused = true;

                            if let iced::mouse::Button::Left = button {
                                if let Some(ratio) = self.osd_state.hover_seek_ratio {
                                    let effective_dur = if self.osd_state.duration_secs > 0 {
                                        self.osd_state.duration_secs
                                    } else {
                                        self.pip_watch_details
                                            .as_ref()
                                            .or(self.watch_details.as_ref())
                                            .and_then(|d| d.video_streams.first())
                                            .map(|s| s.approx_duration_ms / 1000)
                                            .unwrap_or(1)
                                            .max(1)
                                    };
                                    self.is_seeking_drag = true;
                                    let target_secs = (ratio * effective_dur as f32) as u64;
                                    self.osd_state.current_pos_secs = target_secs;
                                    if let Some(player) = &self.player {
                                        player.seek_ms(target_secs * 1000);
                                    }
                                    self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(500));
                                }
                            }
                        } else if matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen) {
                            let was_visible = self.osd_state.is_visible;
                            self.osd_state.on_mouse_move();
                            if self.is_fullscreen && !was_visible {
                                self.sync_player_viewport();
                            }

                            if let iced::mouse::Button::Left = button {
                                if !self.osd_state.has_open_menu() {
                                    if let Some(ratio) = self.osd_state.hover_seek_ratio {
                                        let effective_dur = if self.osd_state.duration_secs > 0 {
                                            self.osd_state.duration_secs
                                        } else {
                                            self.watch_details
                                                .as_ref()
                                                .and_then(|d| d.video_streams.first())
                                                .map(|s| s.approx_duration_ms / 1000)
                                                .unwrap_or(1)
                                                .max(1)
                                        };
                                        self.is_seeking_drag = true;
                                        let target_secs = (ratio * effective_dur as f32) as u64;
                                        self.osd_state.current_pos_secs = target_secs;
                                        if let Some(player) = &self.player {
                                            player.seek_ms(target_secs * 1000);
                                        }
                                        self.seek_suppress_until = Some(std::time::Instant::now() + Duration::from_millis(500));
                                    }
                                }
                            }
                        }
                        if let Some(pos) = self.last_cursor_pos {
                            let cur_search_w = self.current_search_bar_width();
                            let in_suggestions = self.show_suggestions
                                && pos.y >= self.header_height()
                                && pos.y <= 280.0
                                && pos.x >= 168.0
                                && pos.x <= 168.0 + cur_search_w.max(260.0);

                            if self.search_hovered {
                                if !self.search_input_focused {
                                    self.search_input_focused = true;
                                    self.search_hover_exit_at = None;
                                    self.trigger_search_anim(300.0);
                                    if cur_search_w >= 250.0 && self.search_query.trim().len() >= 2 && !self.suggestions.is_empty() {
                                        self.show_suggestions = true;
                                    }
                                }
                            } else if !in_suggestions && self.search_input_focused {
                                self.search_input_focused = false;
                                let is_expanded = self.search_hovered;
                                self.trigger_search_anim(if is_expanded { 300.0 } else { 145.0 });
                                self.show_suggestions = false;
                            }
                        }
                    }
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                        self.is_seeking_drag = false;
                        self.header_drag_pending = None;
                        if let Some(drag) = self.tab_drag.take() {
                            if drag.has_moved {
                                self.save_session();
                                self.config.saved_tabs = self.tabs.clone();
                                self.config.active_tab_idx = self.active_tab_idx;
                                self.config.save_async();
                            }
                        }
                    }
                    iced::Event::Mouse(iced::mouse::Event::CursorEntered) => {
                        if Some(win_id) == self.pip_window_id {
                            self.pip_cursor_hovered = true;
                            self.osd_state.on_mouse_move();
                        } else if matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen) {
                            self.osd_state.on_mouse_move();
                        }
                    }
                    iced::Event::Mouse(iced::mouse::Event::CursorLeft) => {
                        if Some(win_id) == self.pip_window_id {
                            self.pip_cursor_hovered = false;
                            self.pip_cursor_pos = None;
                        }
                        self.osd_state.hover_seek_ratio = None;
                        self.is_seeking_drag = false;
                    }
                    iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                        self.is_ctrl_pressed = modifiers.control() || modifiers.command();
                        return Task::none();
                    }
                    iced::Event::Keyboard(iced::keyboard::Event::KeyReleased { modifiers, .. }) => {
                        self.is_ctrl_pressed = modifiers.control() || modifiers.command();
                        return Task::none();
                    }
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                        self.is_ctrl_pressed = modifiers.control() || modifiers.command();
                        if self.show_auth_modal {
                            if let Key::Named(Named::Escape) = key {
                                self.show_auth_modal = false;
                                return Task::none();
                            }
                        } else {
                            let has_ctrl = modifiers.control() || modifiers.command();
                            if has_ctrl {
                                match &key {
                                    Key::Named(Named::Tab) => {
                                        if !self.tabs.is_empty() {
                                            let next = match self.active_tab_idx {
                                                Some(cur) => {
                                                    if modifiers.shift() {
                                                        if cur == 0 { self.tabs.len() - 1 } else { cur - 1 }
                                                    } else {
                                                        (cur + 1) % self.tabs.len()
                                                    }
                                                }
                                                None => 0,
                                            };
                                            return self.update(Message::SelectTab(next));
                                        }
                                    }
                                    Key::Character(c) if c == "w" || c == "W" || c == "\u{17}" => {
                                        if let Some(active) = self.active_tab_idx {
                                            return self.update(Message::CloseTab(active));
                                        }
                                    }
                                    Key::Character(c) if c == "t" || c == "T" || c == "\u{14}" => {
                                        if modifiers.shift() {
                                            return self.update(Message::RestoreClosedTab);
                                        } else {
                                            return self.update(Message::OpenEmptyTab);
                                        }
                                    }
                                    _ => {}
                                }
                            } else if self.search_input_focused {
                                if let Key::Named(Named::Escape) = key {
                                    self.search_input_focused = false;
                                    let is_expanded = self.search_hovered;
                                    self.trigger_search_anim(if is_expanded { 300.0 } else { 145.0 });
                                    self.show_suggestions = false;
                                    return Task::none();
                                }
                            } else {
                                let is_watching = matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen)
                                    || self.pip_window_id.is_some();
                                match key {
                                    Key::Named(Named::Space) if is_watching => return self.update(Message::PlayPauseToggle),
                                    Key::Named(Named::Escape) if self.show_suggestions => {
                                        self.show_suggestions = false;
                                        return Task::none();
                                    }
                                    Key::Named(Named::Escape) if self.search_input_focused => {
                                        self.search_input_focused = false;
                                        let is_expanded = self.search_hovered;
                                        self.trigger_search_anim(if is_expanded { 300.0 } else { 145.0 });
                                        self.show_suggestions = false;
                                        return Task::none();
                                    }
                                    Key::Named(Named::Escape) if self.osd_state.has_open_menu() => {
                                        return self.update(Message::CloseOsdMenus);
                                    }
                                    Key::Named(Named::Escape) if self.is_fullscreen => {
                                        return self.update(Message::ToggleFullscreen);
                                    }
                                    Key::Named(Named::Escape) if Some(win_id) == self.pip_window_id => {
                                        return self.update(Message::ClosePip);
                                    }
                                    Key::Named(Named::ArrowLeft) if is_watching => {
                                        return self.update(Message::SeekRelative(-5));
                                    }
                                    Key::Named(Named::ArrowRight) if is_watching => {
                                        return self.update(Message::SeekRelative(5));
                                    }
                                    Key::Named(Named::ArrowUp) if is_watching => {
                                        let new_vol = (self.osd_state.volume + 0.05).min(1.0);
                                        return self.update(Message::VolumeChanged(new_vol));
                                    }
                                    Key::Named(Named::ArrowDown) if is_watching => {
                                        let new_vol = (self.osd_state.volume - 0.05).max(0.0);
                                        return self.update(Message::VolumeChanged(new_vol));
                                    }
                                    Key::Character(c) if is_watching && (c == "k" || c == "K") => {
                                        return self.update(Message::PlayPauseToggle);
                                    }
                                    Key::Character(c) if is_watching && (c == "j" || c == "J") => {
                                        return self.update(Message::SeekRelative(-10));
                                    }
                                    Key::Character(c) if is_watching && (c == "l" || c == "L") => {
                                        return self.update(Message::SeekRelative(10));
                                    }
                                    Key::Character(c) if is_watching && (c == "m" || c == "M") => {
                                        return self.update(Message::ToggleMute);
                                    }
                                    Key::Character(c) if is_watching && (c == "t" || c == "T") => {
                                        return self.update(Message::ToggleTheater);
                                    }
                                    Key::Character(c) if is_watching && (c == "c" || c == "C") => {
                                        return self.update(Message::ToggleCaptions);
                                    }
                                    Key::Character(c) if is_watching && (c == "f" || c == "F") => {
                                        return self.update(Message::ToggleFullscreen);
                                    }
                                    Key::Character(c) if is_watching && (c == "i" || c == "I" || c == "p" || c == "P") => {
                                        return self.update(Message::TogglePip);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    iced::Event::Window(iced::window::Event::Closed)
                    | iced::Event::Window(iced::window::Event::CloseRequested) => {
                        if Some(win_id) == self.pip_window_id {
                            return self.update(Message::ClosePip);
                        } else if Some(win_id) == self.main_window_id {
                            if self.config.close_to_tray {
                                self.is_window_hidden = true;
                                self.main_window_id = None;
                                self.save_session();
                                self.config.save();
                                if !self.is_fullscreen && self.pip_window_id.is_none() {
                                    save_window_state(self.window_size.0, self.window_size.1, self.is_maximized);
                                }
                                let closing_main_surf = std::mem::replace(&mut self.main_window_handles.1, 0);
                                if let Some(player) = &self.player {
                                    if self.pip_window_id.is_none() {
                                        player.set_rendering_active(false);
                                        player.detach_surface_sync(closing_main_surf, 0);
                                    }
                                }
                                // Show the tray icon now that we're minimizing to tray
                                crate::tray::set_tray_visible(true);
                                return window::close(win_id);
                            }

                            if self.pip_window_id.is_some() {
                                trigger_save_kwin_pip_position();
                            }
                            self.save_session();
                            self.config.save();
                            if !self.is_fullscreen && self.pip_window_id.is_none() {
                                save_window_state(self.window_size.0, self.window_size.1, self.is_maximized);
                            }
                            // Release the Wayland video subsurface before the display dies, then exit
                            // directly: wgpu's eglTerminate on a closed wl_display segfaults on drop.
                            if let Some(player) = self.player.as_ref() {
                                player.shutdown_sync();
                            }
                            std::process::exit(0);
                        }
                    }
                    iced::Event::Window(iced::window::Event::Focused) => {
                        self.focused_window = Some(win_id);
                        self.is_window_focused = true;
                        if Some(win_id) == self.main_window_id {
                            self.is_window_minimized = false;
                            if self.pip_window_id.is_none() {
                                self.sync_player_viewport();
                            }
                        }
                        let is_recent_toggle = self.last_pip_toggle
                            .map(|t| t.elapsed() < Duration::from_millis(350))
                            .unwrap_or(false);
                        if Some(win_id) == self.main_window_id
                            && self.auto_pip_triggered_by_unfocus
                            && self.pip_window_id.is_some()
                            && !is_recent_toggle
                        {
                            self.auto_pip_triggered_by_unfocus = false;
                            return self.update(Message::ClosePip);
                        }
                    }
                    iced::Event::Window(iced::window::Event::Unfocused) => {
                        if self.hovered_card_id.is_some() || self.hover_preview_player.is_some() {
                            self.hovered_card_id = None;
                            self.hover_started_at = None;
                            self.stop_hover_preview();
                        }
                        if self.focused_window == Some(win_id) {
                            self.focused_window = None;
                            self.is_window_focused = false;
                        }
                        let is_recent_toggle = self.last_pip_toggle
                            .map(|t| t.elapsed() < Duration::from_millis(350))
                            .unwrap_or(false);
                        if Some(win_id) == self.main_window_id
                            && self.config.auto_pip_on_unfocus
                            && self.pip_window_id.is_none()
                            && !is_recent_toggle
                            && (self.watch_details.is_some() || self.playing_video_id.is_some())
                        {
                            let is_active = self.player.as_ref().map(|p| p.is_playing() || p.get_position_ms() > 0).unwrap_or(false);
                            if is_active {
                                self.auto_pip_triggered_by_unfocus = true;
                                return self.update(Message::TogglePip);
                            }
                        } else if Some(win_id) == self.main_window_id && self.pip_window_id.is_none() {
                            let is_active = self.player.as_ref().map(|p| p.is_playing()).unwrap_or(false);
                            if !is_active {
                                crate::power_manager::purge_working_set_on_idle();
                            }
                            return window::get_minimized(win_id).map(|min| Message::WindowMinimizedStatus(min.unwrap_or(false)));
                        }
                    }
                    iced::Event::Window(iced::window::Event::Moved(p)) => {
                        if Some(win_id) == self.pip_window_id {
                            self.config.pip_position = Some((p.x, p.y));
                        }
                    }
                    iced::Event::Window(iced::window::Event::Resized(size)) => {
                        if size.width < 10.0 || size.height < 10.0 {
                            if Some(win_id) == self.main_window_id {
                                self.is_window_minimized = true;
                                if let Some(player) = &self.player {
                                    if self.pip_window_id.is_none() {
                                        player.set_rendering_active(false);
                                    }
                                }
                            }
                            return Task::none();
                        } else if Some(win_id) == self.main_window_id {
                            self.is_window_minimized = false;
                        }
                        if Some(win_id) == self.pip_window_id {
                            self.pip_window_size = (size.width, size.height);
                            self.config.pip_size = Some((size.width, size.height));
                            if let Some(player) = &self.player {
                                player.set_underlay(true);
                                player.set_viewport(0, 0, size.width as i32, size.height as i32);
                                player.set_rendering_active(true);
                            }
                            return Task::none();
                        } else if Some(win_id) == self.main_window_id || self.main_window_id.is_none() {
                            let width_changed = (self.window_size.0 - size.width).abs() > 0.5;
                            self.window_size = (size.width, size.height);
                            if width_changed {
                                // Tab measurements are relative to the previous width.
                                self.tabs_max_scroll_x = 0.0;
                                self.tabs_viewport_width = 0.0;
                                self.tabs_first_row_width = 0.0;
                            }
                            if self.pip_window_id.is_none() {
                                self.sync_player_viewport();
                            }
                            if !self.is_fullscreen && self.pip_window_id.is_none() {
                                return window::get_maximized(win_id).map(Message::WindowMaximized);
                            } else {
                                return Task::none();
                            }
                        } else {
                            return Task::none();
                        }
                    }
                    iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta }) => {
                        let lines = match delta {
                            iced::mouse::ScrollDelta::Lines { y, .. } => y,
                            iced::mouse::ScrollDelta::Pixels { y, .. } => y / 135.0,
                        };
                        if lines.abs() > 0.005 {
                            if Some(win_id) == self.pip_window_id {
                                if self.is_ctrl_pressed {
                                    let scale = if lines > 0.0 { 1.10 } else { 0.90 };
                                    return self.update(Message::ScalePip(scale));
                                } else {
                                    self.volume_wheel_accum += lines;
                                    // Each notch (~1.0 line delta) changes volume by ~2.5% (smooth, not jumpy)
                                    let steps = (self.volume_wheel_accum / 0.50) as i32;
                                    if steps != 0 {
                                        self.volume_wheel_accum -= (steps as f32) * 0.50;
                                        let vol_delta = (steps as f32) * 0.025;
                                        let new_vol = (self.osd_state.volume + vol_delta).clamp(0.0, 1.0);
                                        return self.update(Message::VolumeChanged(new_vol));
                                    }
                                }
                            } else if self.is_fullscreen {
                                self.volume_wheel_accum += lines;
                                let steps = (self.volume_wheel_accum / 0.50) as i32;
                                if steps != 0 {
                                    self.volume_wheel_accum -= (steps as f32) * 0.50;
                                    let vol_delta = (steps as f32) * 0.025;
                                    let new_vol = (self.osd_state.volume + vol_delta).clamp(0.0, 1.0);
                                    return self.update(Message::VolumeChanged(new_vol));
                                }
                            } else if matches!(self.current_view, ViewMode::Watch(_)) {
                                // In normal windowed watch mode, ONLY change volume if hovering over the volume control area
                                // (bottom-left corner of the video player: mute icon + volume slider)
                                let (px, py, _pw, ph) = self.get_windowed_player_rect();
                                let in_volume_control_area = if let Some(pos) = self.last_cursor_pos {
                                    // Controls row is at bottom of player: py + ph - 60.0 to py + ph
                                    // Volume section is on left: px + 36.0 to px + 195.0
                                    let y_min = py + ph - 64.0;
                                    let y_max = py + ph;
                                    let x_min = px + 36.0;
                                    let x_max = px + 195.0;
                                    pos.x >= x_min && pos.x <= x_max && pos.y >= y_min && pos.y <= y_max
                                } else {
                                    false
                                };

                                if in_volume_control_area {
                                    self.volume_wheel_accum += lines;
                                    let steps = (self.volume_wheel_accum / 0.50) as i32;
                                    if steps != 0 {
                                        self.volume_wheel_accum -= (steps as f32) * 0.50;
                                        let vol_delta = (steps as f32) * 0.025;
                                        let new_vol = (self.osd_state.volume + vol_delta).clamp(0.0, 1.0);
                                        return self.update(Message::VolumeChanged(new_vol));
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
                Task::none()
            }

            Message::TriggerFullBuffer(video_id) => {
                // Live streams must never be automatically downloaded into local cache:
                // they are endless real-time broadcasts without fixed content length.
                if let Some(details) = &self.watch_details {
                    if details.video_id == video_id && details.is_live {
                        return Task::none();
                    }
                }
                if let Some(details) = self.tab_details_cache.get(&video_id) {
                    if details.is_live {
                        return Task::none();
                    }
                }
                if let Some(card) = self.home_videos.iter().find(|v| v.video_id == video_id) {
                    if card.is_live {
                        return Task::none();
                    }
                }

                // Already downloaded on disk: recognize and expose it immediately.
                if self.sync_local_cache_state(&video_id).is_some() {
                    return Task::none();
                }

                let is_current_video = self.playing_video_id.as_deref() == Some(video_id.as_str())
                    || matches!(&self.current_view, ViewMode::Watch(v) if v == &video_id);
                let is_active_tab = self
                    .active_tab_idx
                    .and_then(|i| self.tabs.get(i))
                    .map(|t| t.video_id == video_id)
                    .unwrap_or(false);
                let priority = is_current_video || is_active_tab;

                if let Some(state) = self.buffer_downloads.get(&video_id) {
                    if state.is_complete {
                        return Task::none();
                    }
                    if state.percent > 0 && state.percent < 100 {
                        if priority {
                            set_active_download_video(Some(&video_id));
                        }
                        self.switch_to_progressive_if_needed(&video_id);
                        return Task::none();
                    }
                }
                if priority {
                    set_active_download_video(Some(&video_id));
                }
                let title = self.find_video_title(&video_id);
                self.buffer_downloads.insert(
                    video_id.clone(),
                    BufferDownloadState {
                        title: title.clone(),
                        percent: 1,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        speed_bytes_per_sec: 0,
                        is_complete: false,
                        video_path: None,
                        audio_path: None,
                        started_at: unix_now(),
                    },
                );

                let details_opt = self
                    .watch_details
                    .as_ref()
                    .filter(|d| d.video_id == video_id)
                    .or_else(|| self.tab_details_cache.get(&video_id));
                let known_streams = if let Some(details) = details_opt {
                    let best = select_best_stream(&details.video_streams, &self.config);
                    let audio = select_best_audio_stream(&details.audio_streams, self.config.preferred_audio_lang);
                    best.map(|v| (v.url.clone(), audio.map(|a| a.url.clone())))
                } else {
                    None
                };

                start_full_buffer_task(self.innertube.clone(), video_id, title, known_streams, priority)
            }

            Message::ProgressiveReady(video_id, video_uri, audio_uri) => {
                self.progressive_streams
                    .insert(video_id.clone(), (video_uri.clone(), audio_uri.clone()));
                let pending_matches = self
                    .pending_progressive_playback
                    .as_ref()
                    .map(|p| p.video_id == video_id)
                    .unwrap_or(false);
                if pending_matches && self.player.is_some() {
                    if let Some(pending) = self.pending_progressive_playback.take() {
                        let _ = self.start_stream_playback(
                            &video_id,
                            &video_uri,
                            audio_uri.as_deref(),
                            pending.seek_ms,
                            pending.auto_play,
                            PlaybackSource::Progressive,
                        );
                    }
                } else if self.player.is_some() {
                    let _ = self.switch_to_progressive_if_needed(&video_id);
                }
                Task::none()
            }

            Message::FullBufferTitle(video_id, title) => {
                if let Some(state) = self.buffer_downloads.get_mut(&video_id) {
                    state.title = title.clone();
                }
                crate::cache_manager::save_video_title(&video_id, &title);
                Task::none()
            }

            Message::FullBufferProgress(video_id, pct, done, total, speed) => {
                let title = self.find_video_title(&video_id);
                let state = self.buffer_downloads.entry(video_id).or_insert_with(|| BufferDownloadState {
                    title,
                    percent: pct,
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    speed_bytes_per_sec: 0,
                    is_complete: false,
                    video_path: None,
                    audio_path: None,
                    started_at: unix_now(),
                });
                state.percent = pct;
                state.downloaded_bytes = done;
                state.total_bytes = total;
                state.speed_bytes_per_sec = speed;
                state.is_complete = pct >= 100;
                Task::none()
            }

            Message::FullBufferComplete(video_id, v_path, a_path) => {
                let title = self.find_video_title(&video_id);
                crate::cache_manager::save_video_title(&video_id, &title);
                let size = std::fs::metadata(&v_path).map(|m| m.len()).unwrap_or(0)
                    + a_path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0);
                self.buffer_downloads.insert(
                    video_id.clone(),
                    BufferDownloadState {
                        title,
                        percent: 100,
                        downloaded_bytes: size,
                        total_bytes: size,
                        speed_bytes_per_sec: 0,
                        is_complete: true,
                        video_path: Some(v_path.clone()),
                        audio_path: a_path.clone(),
                        started_at: unix_now(),
                    },
                );

                self.progressive_streams.remove(&video_id);
                if self.playing_video_id.as_deref() == Some(&video_id) {
                    self.osd_state.is_fully_buffered = true;
                }

                // Prune cache if exceeding configured limit and refresh size
                self.prune_and_refresh_cache_task()
            }

            Message::FullBufferError(video_id, err) => {
                eprintln!("[Mitub Full Buffer Error for {video_id}]: {err}");
                let had_pending = self
                    .pending_progressive_playback
                    .as_ref()
                    .map(|p| p.video_id == video_id)
                    .unwrap_or(false);
                let was_progressive = self.playing_video_id.as_deref() == Some(video_id.as_str())
                    && self.progressive_playing_id.as_deref() == Some(video_id.as_str());
                let player_state = self.player.as_ref().map(|p| (p.get_position_ms(), p.is_playing()));
                if let Some(state) = self.buffer_downloads.get_mut(&video_id) {
                    state.percent = 0;
                    state.downloaded_bytes = 0;
                    state.total_bytes = 0;
                    state.speed_bytes_per_sec = 0;
                    state.is_complete = false;
                }
                self.progressive_streams.remove(&video_id);
                if had_pending {
                    if let Some(pending) = self.pending_progressive_playback.take() {
                        let fallback_seek = pending.seek_ms.or_else(|| {
                            if self.osd_state.current_pos_secs >= 1 {
                                Some(self.osd_state.current_pos_secs * 1000)
                            } else {
                                None
                            }
                        });
                        let _ = self.fallback_progressive_to_remote(
                            &video_id,
                            fallback_seek,
                            pending.auto_play,
                        );
                    }
                } else if was_progressive {
                    let (pos_ms, playing_now) = player_state.unwrap_or((
                        self.osd_state.current_pos_secs * 1000,
                        self.osd_state.is_playing,
                    ));
                    let seek_ms = if pos_ms > 500 { Some(pos_ms) } else { None };
                    let _ = self.fallback_progressive_to_remote(&video_id, seek_ms, playing_now);
                }
                Task::none()
            }

            Message::ProfileHoverChanged(hovered) => {
                if hovered != self.profile_hovered {
                    // Launch from the current visual size BEFORE flipping the
                    // hover flag, otherwise the animation starts already at its target.
                    self.trigger_profile_anim(if hovered { 1.0 } else { 0.0 });
                    self.profile_hovered = hovered;
                }
                Task::none()
            }

            Message::SearchHoverChanged(hovered) => {
                if hovered {
                    self.search_hover_exit_at = None;
                    if !self.search_hovered {
                        // Compute the start width before marking hover as active.
                        self.trigger_search_anim(300.0);
                        self.search_hovered = true;
                    }
                } else if self.search_hovered {
                    let is_expanded = self.search_input_focused;
                    self.trigger_search_anim(if is_expanded { 300.0 } else { 145.0 });
                    self.search_hovered = false;
                }
                Task::none()
            }

            Message::DeleteDownloadedVideo(video_id) => {
                self.buffer_downloads.remove(&video_id);
                self.progressive_streams.remove(&video_id);
                if self.playing_video_id.as_deref() == Some(video_id.as_str()) {
                    self.playing_from_local = false;
                    self.osd_state.is_fully_buffered = false;
                }
                self.cached_videos.retain(|(id, _, _, _)| id != &video_id);
                let vid = video_id.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let freed = crate::cache_manager::delete_cached_video(&vid);
                            (crate::cache_manager::get_cache_size_bytes(), freed)
                        })
                        .await
                        .unwrap_or((0, 0))
                    },
                    |(new_size, freed)| Message::VideoDeleted(new_size, freed),
                )
            }

            Message::VideoDeleted(new_size, freed) => {
                self.current_cache_size_bytes = new_size;
                if freed > 0 {
                    self.toast_state = Some(ToastState {
                        icon: ToastIcon::Check,
                        text: format!(
                            "Video eliminado ({} liberados)",
                            crate::cache_manager::format_size(freed)
                        ),
                        created_at: std::time::Instant::now(),
                    });
                    crate::power_manager::trim_process_memory();
                }
                Task::none()
            }

            Message::OpenDownloads => {
                self.snapshot_current_playing_frame();
                if let Some(details) = &self.watch_details {
                    if !details.video_streams.is_empty() {
                        self.tab_details_cache.insert(details.video_id.clone(), details.clone());
                    }
                }
                self.show_auth_modal = false;
                self.previous_view = self.current_view.clone();
                self.current_view = ViewMode::Downloads;
                self.active_tab_idx = None;
                self.show_suggestions = false;
                self.sync_player_viewport();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(crate::cache_manager::list_cached_videos)
                            .await
                            .unwrap_or_default()
                    },
                    Message::DownloadsScanned,
                )
            }

            Message::DownloadsScanned(list) => {
                self.cached_videos = list;
                self.trigger_view_fade();
                Task::none()
            }

            Message::ToggleFullBufferTabs => {
                self.config.full_buffer_tabs = !self.config.full_buffer_tabs;
                self.config.save();
                if self.config.full_buffer_tabs {
                    // Start preloading every tab that is already open (excluding live streams)
                    let ids: Vec<String> = self
                        .tabs
                        .iter()
                        .map(|t| t.video_id.clone())
                        .filter(|v| {
                            if v.is_empty() {
                                return false;
                            }
                            if let Some(details) = self.tab_details_cache.get(v) {
                                if details.is_live {
                                    return false;
                                }
                            }
                            true
                        })
                        .collect();
                    let tasks: Vec<Task<Message>> = ids.into_iter().map(|id| self.update(Message::TriggerFullBuffer(id))).collect();
                    return Task::batch(tasks);
                }
                Task::none()
            }

            Message::SetCacheLimitIndex(idx) => {
                self.config.max_cache_size_bytes = crate::cache_manager::index_to_limit(idx);
                self.config.save();
                self.prune_and_refresh_cache_task()
            }

            Message::ClearCache => {
                self.buffer_downloads.clear();
                self.progressive_streams.clear();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(crate::cache_manager::clear_all_cache)
                            .await
                            .unwrap_or(0)
                    },
                    Message::CacheCleared,
                )
            }

            Message::CacheCleared(freed_bytes) => {
                self.current_cache_size_bytes = 0;
                self.toast_state = Some(ToastState {
                    icon: ToastIcon::Check,
                    text: format!(
                        "Caché de video vaciada ({} liberados)",
                        crate::cache_manager::format_size(freed_bytes)
                    ),
                    created_at: std::time::Instant::now(),
                });
                crate::power_manager::trim_process_memory();
                Task::none()
            }

            Message::SetAutoDeletePeriod(period) => {
                self.config.auto_delete_downloads = period;
                self.config.save_async();
                let task = self.auto_delete_task();
                self.toast_state = Some(ToastState {
                    icon: ToastIcon::None,
                    text: format!("Auto-eliminar descargas: {}", period.label()),
                    created_at: std::time::Instant::now(),
                });
                task
            }

            Message::AutoDeleteFinished(deleted, freed) => {
                if deleted > 0 {
                    self.toast_state = Some(ToastState {
                        icon: ToastIcon::Check,
                        text: format!(
                            "Se eliminaron {} descargas antiguas ({})",
                            deleted,
                            crate::cache_manager::format_size(freed)
                        ),
                        created_at: std::time::Instant::now(),
                    });
                }
                Task::none()
            }

            Message::CacheSizeRefreshed(new_size) => {
                self.current_cache_size_bytes = new_size;
                // Drop buffer entries whose files were pruned from disk
                self.buffer_downloads.retain(|_, st| {
                    !st.is_complete || st.video_path.as_ref().map(|p| p.exists()).unwrap_or(false)
                });
                Task::none()
            }
        }
    }

pub fn calculate_player_geometry(win_w: f32, win_h: f32, theater_mode: bool, scroll_y: f32, header_h: f32) -> (f32, f32, f32, f32) {
    if theater_mode {
        let h = ((win_w * 9.0 / 16.0).min(win_h * 0.7)).round();
        let initial_y = header_h;
        let y = initial_y - scroll_y;
        (0.0, y, win_w, h)
    } else {
        let col_w = (((win_w - 56.0) * 0.75).max(480.0)).round();
        let max_h = (win_h - 140.0).max(360.0);
        let col_h = (((col_w * 9.0 / 16.0).min(max_h))).round();
        let initial_y = header_h + 12.0;
        let y = initial_y - scroll_y;
        (24.0, y, col_w, col_h)
    }
}

    fn get_windowed_player_rect(&self) -> (f32, f32, f32, f32) {
        Self::calculate_player_geometry(self.window_size.0, self.window_size.1, self.theater_mode, self.watch_scroll_y, self.header_height())
    }

    fn get_fitted_video_hole(&self, (x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let dims = self
            .player
            .as_ref()
            .map(|p| p.get_video_dims())
            .unwrap_or((0, 0));
        let (fx, fy, fw, fh) = crate::player::fit_video_in_rect(
            (x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32),
            dims,
        );
        (fx as f32, fy as f32, fw as f32, fh as f32)
    }

    fn sync_player_viewport(&self) {
        if self.pip_window_id.is_some() {
            if let Some(player) = &self.player {
                player.set_rendering_active(true);
            }
            return;
        }
        if let Some(player) = &self.player {
            let is_showing_playing_video = match &self.current_view {
                ViewMode::VideoFullscreen => true,
                ViewMode::Watch(vid) => self.playing_video_id.as_deref() == Some(vid.as_str()),
                _ => false,
            };

            if !is_showing_playing_video {
                player.set_viewport(0, 0, 0, 0);
                player.set_rendering_active(false);
                return;
            }

            if self.is_window_minimized {
                player.set_rendering_active(false);
                return;
            }

            let (win_w, win_h) = self.window_size;
            player.set_underlay(true);

            if let Some((start, is_entering, initial_rect)) = self.fullscreen_anim {
                let elapsed = start.elapsed().as_secs_f32();
                let t = (elapsed / 0.22_f32).clamp(0.0, 1.0);
                let progress = 1.0 - (1.0 - t).powi(3);

                let (start_r, target_r) = if is_entering {
                    (initial_rect, (0.0, 0.0, win_w, win_h))
                } else {
                    ((0.0, 0.0, win_w, win_h), initial_rect)
                };

                let cur_x = start_r.0 + (target_r.0 - start_r.0) * progress;
                let cur_y = start_r.1 + (target_r.1 - start_r.1) * progress;
                let cur_w = (start_r.2 + (target_r.2 - start_r.2) * progress).max(1.0);
                let cur_h = (start_r.3 + (target_r.3 - start_r.3) * progress).max(1.0);

                player.set_rendering_active(true);
                player.set_viewport(cur_x as i32, cur_y as i32, cur_w as i32, cur_h as i32);
            } else if self.is_fullscreen {
                player.set_rendering_active(true);
                player.set_viewport(0, 0, win_w as i32, win_h as i32);
            } else if self.theater_mode {
                let (x, y, w, h) = self.get_windowed_player_rect();
                if (y as i32) + (h as i32) <= 56 {
                    // Completely scrolled off above the 56px header bar
                    player.set_viewport(0, -10000, 1, 1);
                    player.set_rendering_active(false);
                } else {
                    player.set_rendering_active(true);
                    player.set_viewport(x as i32, y as i32, w as i32, h as i32);
                }
            } else {
                let (x, y, w, h) = self.get_windowed_player_rect();
                if (y as i32) + (h as i32) <= 56 {
                    // Completely scrolled off above the 56px header bar
                    player.set_viewport(0, -10000, 1, 1);
                    player.set_rendering_active(false);
                } else {
                    player.set_rendering_active(true);
                    player.set_viewport(x as i32, y as i32, w as i32, h as i32);
                }
            }
        }
    }

    fn update_fullscreen_cursor_visibility(&mut self) -> Task<Message> {
        let should_hide = self.is_fullscreen
            && self.pip_window_id.is_none()
            && !self.osd_state.is_visible
            && self.osd_state.is_playing;

        if should_hide != self.cursor_hidden_fullscreen {
            self.cursor_hidden_fullscreen = should_hide;
            if let Some(main_id) = self.main_window_id {
                return window::set_cursor_visible(main_id, !should_hide);
            }
        }
        Task::none()
    }

    pub fn view(&self, id: Id) -> Element<'_, Message> {
        if Some(id) == self.pip_window_id || (self.main_window_id.is_some() && Some(id) != self.main_window_id) {
            return self.view_pip();
        }
        self.view_main()
    }

    fn view_pip(&self) -> Element<'_, Message> {
        let effective_dur = if self.osd_state.duration_secs > 0 {
            self.osd_state.duration_secs
        } else {
            self.watch_details
                .as_ref()
                .and_then(|d| d.video_streams.first())
                .map(|s| s.approx_duration_ms / 1000)
                .unwrap_or(0)
        };

        let progress_ratio = if effective_dur > 0 {
            (self.osd_state.current_pos_secs as f32 / effective_dur as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let buffered_ratio = if self.osd_state.is_fully_buffered {
            1.0
        } else if effective_dur > 0 {
            (self.osd_state.buffered_pos_secs as f32 / effective_dur as f32).clamp(progress_ratio, 1.0)
        } else {
            0.0
        };

        let target_secs = if let Some(ratio) = self.osd_state.hover_seek_ratio {
            ((ratio.clamp(0.0, 1.0)) * (effective_dur.max(1) as f32)) as u64
        } else {
            self.osd_state.current_pos_secs
        };

        let chapters = self
            .pip_watch_details
            .as_ref()
            .or(self.watch_details.as_ref())
            .map(|d| d.chapters.as_slice())
            .unwrap_or(&[]);

        let chapter_starts: Vec<u64> = chapters.iter().map(|c| c.start_secs).collect();

        let pb_canvas = iced::widget::canvas(ui::osd_controls::ProgressBarProgram {
            progress_ratio,
            buffered_ratio,
            hover_ratio: self.osd_state.hover_seek_ratio,
            chapter_starts,
            duration_secs: effective_dur,
        })
        .width(Length::Fill)
        .height(Length::Fixed(14.0));

        let interactive_seek_bar: Element<'_, Message> = iced::widget::mouse_area(
            container(pb_canvas).width(Length::Fill).padding([2, 0]),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .into();

        let time_label = if let Some(ratio) = self.osd_state.hover_seek_ratio {
            let hover_secs = ((ratio.clamp(0.0, 1.0)) * (effective_dur.max(1) as f32)) as u64;
            format!(
                "{} ({}) / {}",
                ui::osd_controls::format_duration(self.osd_state.current_pos_secs),
                ui::osd_controls::format_duration(hover_secs),
                ui::osd_controls::format_duration(effective_dur)
            )
        } else {
            format!(
                "{} / {}",
                ui::osd_controls::format_duration(self.osd_state.current_pos_secs),
                ui::osd_controls::format_duration(effective_dur)
            )
        };

        let max_ch_len = if self.pip_window_size.0 < 340.0 {
            26
        } else if self.pip_window_size.0 < 440.0 {
            40
        } else {
            65
        };
        let chapter_label: Option<String> = if !chapters.is_empty() {
            chapters
                .iter()
                .rev()
                .find(|c| c.start_secs <= target_secs)
                .or_else(|| chapters.first())
                .map(|active_ch| {
                    let title = if active_ch.title.chars().count() > max_ch_len {
                        let mut s: String = active_ch.title.chars().take(max_ch_len.saturating_sub(3)).collect();
                        s.push_str("...");
                        s
                    } else {
                        active_ch.title.clone()
                    };
                    format!("•  {title}")
                })
        } else {
            None
        };

        let back_10_btn = iced::widget::button(
            iced::widget::text("-10s").size(11).color(COLOR_TEXT_PRIMARY),
        )
        .style(ghost_button)
        .padding([4, 7])
        .on_press(Message::SeekRelative(-10));

        let play_btn = iced::widget::button(if self.osd_state.is_playing {
            ui::icons::icon_pause(16.0)
        } else {
            ui::icons::icon_play(16.0)
        })
        .style(ghost_button)
        .padding([5, 8])
        .on_press(Message::PlayPauseToggle);

        let fwd_10_btn = iced::widget::button(
            iced::widget::text("+10s").size(11).color(COLOR_TEXT_PRIMARY),
        )
        .style(ghost_button)
        .padding([4, 7])
        .on_press(Message::SeekRelative(10));

        let controls_row = iced::widget::row![
            back_10_btn,
            play_btn,
            fwd_10_btn,
            iced::widget::text(time_label).size(11).color(COLOR_TEXT_SECONDARY),
            iced::widget::Space::with_width(Length::Fill),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center);

        let mut bottom_col = iced::widget::column![].spacing(3).padding([6, 10]);

        if let Some(ch) = chapter_label {
            bottom_col = bottom_col.push(
                iced::widget::row![
                    iced::widget::text(ch)
                        .size(11)
                        .color(if self.osd_state.hover_seek_ratio.is_some() {
                            iced::Color::from_rgb8(0xff, 0xff, 0xff)
                        } else {
                            COLOR_TEXT_SECONDARY
                        })
                ]
                .width(Length::Fill)
            );
        }

        bottom_col = bottom_col.push(interactive_seek_bar);
        bottom_col = bottom_col.push(controls_row);

        let bottom_controls = container(bottom_col)
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgba(0.04, 0.04, 0.04, 0.85).into()),
                ..container::Style::default()
            })
            .width(Length::Fill);

        // Top-right in-video Close/Reattach button ("X" like Android YouTube & Firefox PiP)
        let top_right_close_btn: Element<'_, Message> = container(
            iced::widget::button(
                container(ui::icons::icon_close(14.0))
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .style(|_t, status| match status {
                iced::widget::button::Status::Hovered => iced::widget::button::Style {
                    background: Some(iced::Color::from_rgba8(0xee, 0x22, 0x22, 0.90).into()),
                    border: iced::border::rounded(14),
                    ..iced::widget::button::Style::default()
                },
                _ => iced::widget::button::Style {
                    background: Some(iced::Color::from_rgba8(0x11, 0x11, 0x11, 0.75).into()),
                    border: iced::border::rounded(14),
                    ..iced::widget::button::Style::default()
                },
            })
            .padding(6)
            .on_press(Message::ClosePip),
        )
        .padding(8)
        .into();

        let top_bar_overlay = container(
            iced::widget::row![
                iced::widget::Space::with_width(Length::Fill),
                top_right_close_btn,
            ]
            .width(Length::Fill)
            .align_y(iced::Alignment::Center),
        )
        .width(Length::Fill)
        .align_y(iced::alignment::Vertical::Top)
        .style(ui::theme::transparent_player_container);

        let show_pip_osd = self.pip_cursor_hovered || !self.osd_state.is_playing || self.osd_state.is_visible;

        let drag_area: Element<'_, Message> = iced::widget::mouse_area(
            iced::widget::Space::new(Length::Fill, Length::Fill),
        )
        .on_press(Message::StartPipDrag)
        .into();

        let border_size = 7.0;
        let corner_size = 14.0;

        let right_handle: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fixed(border_size), Length::Fill))
                .interaction(iced::mouse::Interaction::ResizingHorizontally)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::Right)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .into();

        let left_handle: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fixed(border_size), Length::Fill))
                .interaction(iced::mouse::Interaction::ResizingHorizontally)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::Left)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Left)
        .into();

        let bottom_handle: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fill, Length::Fixed(border_size)))
                .interaction(iced::mouse::Interaction::ResizingVertically)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::Bottom)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(iced::alignment::Vertical::Bottom)
        .into();

        let top_handle: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fill, Length::Fixed(border_size)))
                .interaction(iced::mouse::Interaction::ResizingVertically)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::Top)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(iced::alignment::Vertical::Top)
        .into();

        let br_corner: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fixed(corner_size), Length::Fixed(corner_size)))
                .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::BottomRight)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Bottom)
        .into();

        let bl_corner: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fixed(corner_size), Length::Fixed(corner_size)))
                .interaction(iced::mouse::Interaction::ResizingDiagonallyUp)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::BottomLeft)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Left)
        .align_y(iced::alignment::Vertical::Bottom)
        .into();

        let tl_corner: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fixed(corner_size), Length::Fixed(corner_size)))
                .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::TopLeft)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Left)
        .align_y(iced::alignment::Vertical::Top)
        .into();

        let tr_corner: Element<'_, Message> = container(
            iced::widget::mouse_area(iced::widget::Space::new(Length::Fixed(corner_size), Length::Fixed(corner_size)))
                .interaction(iced::mouse::Interaction::ResizingDiagonallyUp)
                .on_press(Message::StartPipEdgeResize(PipResizeEdge::TopRight)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Top)
        .into();

        let is_first_frame_ready = self.player.as_ref().map(|p| p.is_first_frame_rendered()).unwrap_or(false);
        let video_frame = if is_first_frame_ready {
            self.player.as_ref().and_then(|p| p.get_current_frame())
        } else {
            None
        };
        let mut layers: Vec<Element<'_, Message>> = Vec::new();
        let pip_plane_active = self.pip_surface_handle != 0
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.is_plane_active_on(self.pip_surface_handle));

        if pip_plane_active {
            // The PiP surface is transparent inside the aspect-fitted video
            // hole and opaque black around it (for any letterbox/pillarbox
            // margins during interactive resize).
            let (pw, ph) = self.pip_window_size;
            let hole = self.get_fitted_video_hole((0.0, 0.0, pw, ph));
            layers.push(ui::pip_backdrop(hole));
        } else if let Some(frame) = video_frame {
            layers.push(
                crate::ui::video_widget::video_shader_pip(frame),
            );
        } else {
            // Video is paused or buffering its first frame: render solid black base and thumbnail poster
            // to avoid transparent window on initial pause or before first frame
            let pip_vid_opt = self.pip_watch_details.as_ref().map(|d| d.video_id.clone())
                .or_else(|| self.playing_video_id.clone());
            let poster_img = pip_vid_opt.as_ref().and_then(|vid| {
                self.tab_cached_frames.get(vid)
                    .or_else(|| {
                        self.tabs.iter().find(|t| &t.video_id == vid && !t.thumbnail_url.is_empty())
                            .and_then(|t| self.thumbnail_cache.get(&t.thumbnail_url))
                    })
                    .or_else(|| {
                        let thumb_url = format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg");
                        self.thumbnail_cache.get(&thumb_url)
                    })
            });

            if let Some(h) = poster_img {
                layers.push(
                    container(
                        iced::widget::image(h.clone())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .content_fit(iced::ContentFit::Cover)
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(|_t| container::Style {
                        background: Some(iced::Color::BLACK.into()),
                        ..container::Style::default()
                    })
                    .into()
                );
            } else {
                layers.push(
                    container(iced::widget::Space::new(Length::Fill, Length::Fill))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(|_t| container::Style {
                            background: Some(iced::Color::BLACK.into()),
                            ..container::Style::default()
                        })
                        .into()
                );
            }
        }

        // Layer 1: drag_area directly over video
        layers.push(drag_area);

        // Layer 2: seek feedback animation
        if let Some(anim) = self.osd_state.seek_anim {
            if anim.last_tap_time.elapsed().as_secs_f32() < 0.65 {
                layers.push(
                    container(
                        iced::widget::canvas(ui::osd_controls::SeekFeedbackProgram { anim })
                            .width(Length::Fill)
                            .height(Length::Fill),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(ui::theme::transparent_player_container)
                    .into(),
                );
            }
        }

        // Layer 3: OSD controls (top close button & bottom controls)
        if show_pip_osd {
            layers.push(top_bar_overlay.into());
            layers.push(
                container(bottom_controls)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(iced::alignment::Vertical::Bottom)
                    .style(ui::theme::transparent_player_container)
                    .into(),
            );
        }

        // Layer 3.5: Volume/toast HUD
        if let Some(st) = &self.toast_state {
            let elapsed = st.created_at.elapsed().as_secs_f32();
            let max_d = if matches!(st.icon, ToastIcon::VolumeHigh | ToastIcon::VolumeLow | ToastIcon::VolumeMute) { 1.4 } else { 2.2 };
            if elapsed < max_d {
                let alpha = if elapsed > max_d - 0.3 {
                    ((max_d - elapsed) / 0.3).clamp(0.0, 1.0)
                } else if elapsed < 0.15 {
                    (elapsed / 0.15).clamp(0.0, 1.0)
                } else {
                    1.0
                };

                let icon_el: Element<'_, Message> = match st.icon {
                    ToastIcon::VolumeHigh => ui::icons::icon_volume(15.0),
                    ToastIcon::VolumeLow => ui::icons::icon_volume_low(15.0),
                    ToastIcon::VolumeMute => ui::icons::icon_volume_mute(15.0),
                    ToastIcon::Check => ui::icons::icon_check_circle(15.0),
                    ToastIcon::None => iced::widget::Space::with_width(Length::Fixed(0.0)).into(),
                };

                let has_icon = st.icon != ToastIcon::None;
                let toast_badge = container(
                    iced::widget::row![
                        icon_el,
                        text(st.text.clone())
                            .size(13)
                            .color(COLOR_TEXT_PRIMARY),
                    ]
                    .spacing(if has_icon { 8 } else { 0 })
                    .align_y(iced::Alignment::Center)
                )
                .padding([6, 14])
                .style(move |_t| container::Style {
                    background: Some(iced::Color::from_rgba(0.06, 0.06, 0.08, 0.90 * alpha).into()),
                    border: iced::border::rounded(14)
                        .color(iced::Color::from_rgba(1.0, 1.0, 1.0, 0.20 * alpha))
                        .width(1.0),
                    shadow: iced::Shadow {
                        color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.40 * alpha),
                        offset: iced::Vector::new(0.0, 2.0),
                        blur_radius: 8.0,
                    },
                    ..container::Style::default()
                });

                layers.push(
                    container(toast_badge)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(iced::alignment::Horizontal::Center)
                        .align_y(iced::alignment::Vertical::Center)
                        .into()
                );
            }
        }

        // Layer 4: Native border resize handles with proper directional cursor icons
        layers.push(right_handle);
        layers.push(left_handle);
        layers.push(bottom_handle);
        layers.push(top_handle);
        layers.push(br_corner);
        layers.push(bl_corner);
        layers.push(tl_corner);
        layers.push(tr_corner);

        container(iced::widget::stack(layers).width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_t| container::Style {
                background: Some(iced::Color::TRANSPARENT.into()),
                ..container::Style::default()
            })
            .into()
    }

    fn view_main(&self) -> Element<'_, Message> {
        let blur_amount = self.view_transition_alpha.clamp(0.0, 1.0);
        let view_fade = if matches!(
            self.current_view,
            ViewMode::Home | ViewMode::Subscriptions | ViewMode::History | ViewMode::Downloads
        ) {
            self.view_fade_alpha.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let is_pip_active = self.pip_window_id.is_some();
        if self.is_fullscreen {
            if let Some(details) = &self.watch_details {
                let fs_viewport_w = self.window_size.0 as u16;
                let fs_viewport_h = self.window_size.1 as u16;
                let is_active_video = self.playing_video_id.as_deref() == Some(&details.video_id);
                let is_this_video_in_pip = self.pip_window_id.is_some() && is_active_video;
                let blurred_poster = self.blurred_posters.get(&details.video_id);
                let sharp_poster_override = self
                    .tab_cached_frames
                    .get(&details.video_id)
                    .or_else(|| {
                        self.tabs
                            .iter()
                            .find(|t| t.video_id == details.video_id && !t.thumbnail_url.is_empty())
                            .and_then(|t| self.thumbnail_cache.get(&t.thumbnail_url))
                    });
                let buffer_status = self.buffer_downloads.get(&details.video_id).map(|s| (s.percent, s.is_complete, s.downloaded_bytes, s.total_bytes, s.speed_bytes_per_sec));
                let video_frame = if is_active_video
                    && !is_this_video_in_pip
                    && self.player.as_ref().map(|p| p.is_first_frame_rendered()).unwrap_or(false)
                {
                    self.player.as_ref().and_then(|p| p.get_current_frame())
                } else {
                    None
                };

                let osd_ref = if is_active_video {
                    &self.osd_state
                } else {
                    &self.inactive_tab_osd_state
                };

                let main_plane_active = !is_pip_active
                    && is_active_video
                    && !is_this_video_in_pip
                    && self.main_window_handles.1 != 0
                    && self
                        .player
                        .as_ref()
                        .is_some_and(|p| p.is_plane_active_on(self.main_window_handles.1));

                let fs_view = view_watch_page(
                    details,
                    osd_ref,
                    &self.live_messages,
                    &self.playback_queue,
                    self.autoplay_next,
                    &self.thumbnail_cache,
                    &self.blurred_thumbnails,
                    blurred_poster,
                    sharp_poster_override,
                    video_frame,
                    0.0,
                    self.theater_mode,
                    self.is_fullscreen,
                    is_this_video_in_pip,
                    main_plane_active,
                    self.description_expanded,
                    self.chat_collapsed,
                    &self.description_content,
                    fs_viewport_w,
                    fs_viewport_h,
                    self.window_size.1,
                    self.config.card_style,
                    Message::VideoHitboxClicked,
                    Message::CloseOsdMenus,
                    Message::PlayPauseToggle,
                    Message::RetryPlayback,
                    Message::Seek,
                    Message::VolumeChanged,
                    Message::ToggleMute,
                    Message::ToggleQualityMenu,
                    Message::SelectQuality,
                    Message::ToggleSaveDefaultQuality,
                    Message::SetPreferredCodec,
                    Message::ToggleAudioMenu,
                    Message::SelectAudioTrack,
                    Message::ToggleSpeedMenu,
                    Message::ChangePlaybackRate,
                    Message::ToggleCaptions,
                    Message::SelectCaptionTrack,
                    Message::TogglePip,
                    Message::ToggleTheater,
                    Message::ToggleFullscreen,
                    Message::ToggleSubscribe,
                    Message::LikeVideo,
                    Message::DislikeVideo,
                    buffer_status,
                    Message::TriggerFullBuffer(details.video_id.clone()),
                    Message::DeleteDownloadedVideo(details.video_id.clone()),
                    Message::OpenVideo,
                    Message::OpenVideoInNewTab,
                    Message::OpenChannel,
                    Message::AddToQueue,
                    Message::RemoveFromQueue,
                    Message::ClearQueue,
                    Message::ToggleAutoplay,
                    Message::OpenUrl,
                    Message::CopyShareUrl,
                    Message::CopyDescription,
                    Message::CopyComment,
                    Message::ToggleDescription,
                    Message::ToggleChat,
                    Message::DescriptionAction,
                    Message::WatchScrolled,
                );
                if main_plane_active {
                    let hole = self.get_fitted_video_hole((0.0, 0.0, self.window_size.0, self.window_size.1));
                    return stack![ui::pip_backdrop(hole), fs_view]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into();
                }
                return fs_view;
            }
        }

        let is_authed = self.auth_status.starts_with("[OK]");
        let is_subscriptions = matches!(self.current_view, ViewMode::Subscriptions);
        let is_history = matches!(self.current_view, ViewMode::History);
        let is_downloads = matches!(self.current_view, ViewMode::Downloads);
        let is_home = matches!(self.current_view, ViewMode::Home);
        let newly_opened = self.tab_opened_anim.and_then(|(idx, inst)| {
            let el = inst.elapsed().as_secs_f32();
            if el < 1.5 {
                Some((idx, el))
            } else {
                None
            }
        });
        let shaking_tab = self.tab_shake_anim.and_then(|(idx, inst)| {
            let el = inst.elapsed().as_secs_f32();
            if el < 0.6 {
                Some((idx, el))
            } else {
                None
            }
        });
        let is_video_playing = self.osd_state.is_playing
            && self.player.as_ref().map(|p| p.is_playing()).unwrap_or(false);

        let search_bar_w = self.current_search_bar_width();

        let header = view_header_bar(
            &self.search_query,
            search_bar_w,
            self.search_input_focused,
            self.search_focus_glow,
            self.config.incognito_mode,
            &self.suggestions,
            self.show_suggestions,
            self.power_profile,
            is_authed,
            self.user_display_name.as_deref(),
            self.user_avatar_handle.as_ref(),
            self.current_profile_expand(),
            is_subscriptions,
            is_history,
            is_downloads,
            is_home,
            &self.tabs,
            self.active_tab_idx,
            self.hovered_tab.map(|(idx, _)| idx),
            self.tab_drag.as_ref().map(|d| d.tab_idx),
            self.playing_video_id.as_deref(),
            is_video_playing,
            newly_opened,
            shaking_tab,
            self.window_size.0,
            self.tabs_scroll_x,
            self.tabs_max_scroll_x,
            self.tabs_first_row_width,
            self.config.tab_two_rows,
            self.tab_two_rows_progress,
            self.config.custom_titlebar,
            self.is_maximized,
            Message::SearchInputChanged,
            Message::SearchSubmitted,
            Message::SearchHoverChanged,
            Message::SelectSuggestion,
            Message::GoHome,
            Message::GoBack,
            Message::OpenSubscriptions,
            Message::OpenHistory,
            Message::OpenDownloads,
            Message::ToggleAccountSwitcher,
            Message::ProfileHoverChanged,
            Message::ReloadFeed,
            Message::SelectTab,
            Message::TabPressed,
            Message::CloseTab,
            Message::TabHoverChanged,
            Message::TabsScrolled,
            Message::TabsFirstRowScrolled,
            Message::ScrollTabsLeft,
            Message::ScrollTabsRight,
            Message::HeaderDragPressed,
            Message::HeaderRightClicked,
            Message::MinimizeMainWindow,
            Message::ToggleMaximizeMainWindow,
            Message::CloseMainWindow,
        );

        let hovered_card_state = self
            .hover_anim_card_id
            .as_deref()
            .filter(|_| self.hover_anim_progress > 0.0)
            .map(|id| (id, self.hover_anim_progress));

        let content: Element<'_, Message> = match &self.current_view {
            ViewMode::Home => {
                let show_sidebar = self.config.show_subscriptions_sidebar && self.window_size.0 >= 900.0;
                let grid_width = if show_sidebar {
                    (self.window_size.0 - SUBSCRIPTIONS_SIDEBAR_WIDTH).max(280.0)
                } else {
                    self.window_size.0
                };
                let hover_preview_view = self
                    .hover_preview_video_id
                    .as_deref()
                    .or_else(|| self.hover_preview_requested_id.as_deref())
                    .map(|vid| HoverPreviewView {
                        video_id: vid,
                        frame: self
                            .hover_preview_frame
                            .as_ref()
                            .filter(|_| self.hover_preview_video_id.as_deref() == Some(vid)),
                        muted: self.hover_preview_muted,
                        position_secs: self.hover_preview_pos,
                        duration_secs: self.hover_preview_dur,
                        is_loading: self.hover_preview_requested_id.as_deref() == Some(vid)
                            && self.hover_preview_frame.is_none(),
                    });
                let grid = view_home_grid(
                    &self.home_videos,
                    &self.thumbnail_cache,
                    &self.blurred_thumbnails,
                    blur_amount,
                    grid_width,
                    self.config.card_style,
                    self.config.home_columns,
                    self.is_loading_more_feed,
                    hovered_card_state,
                    &self.card_tints,
                    hover_preview_view,
                    Message::OpenVideo,
                    Message::OpenVideoInNewTab,
                    Message::OpenChannel,
                    Message::CardHoverEnter,
                    Message::CardHoverExit,
                    Message::ToggleHoverPreviewMute,
                    Message::SeekHoverPreview,
                    Message::HomeScrolled,
                );
                if show_sidebar {
                    row![
                        view_subscriptions_sidebar(
                            &self.subscribed_channels,
                            &self.thumbnail_cache,
                            Message::OpenChannel,
                            Message::OpenSubscriptions,
                        ),
                        grid,
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                } else {
                    grid
                }
            }
            ViewMode::Subscriptions => view_home_grid(
                &self.home_videos,
                &self.thumbnail_cache,
                &self.blurred_thumbnails,
                blur_amount,
                self.window_size.0,
                self.config.card_style,
                self.config.home_columns,
                self.is_loading_more_feed,
                hovered_card_state,
                &self.card_tints,
                None,
                Message::OpenVideo,
                Message::OpenVideoInNewTab,
                Message::OpenChannel,
                Message::CardHoverEnter,
                Message::CardHoverExit,
                Message::ToggleHoverPreviewMute,
                Message::SeekHoverPreview,
                Message::HomeScrolled,
            ),
            ViewMode::History => view_home_grid(
                &self.home_videos,
                &self.thumbnail_cache,
                &self.blurred_thumbnails,
                blur_amount,
                self.window_size.0,
                self.config.card_style,
                self.config.home_columns,
                self.is_loading_more_feed,
                hovered_card_state,
                &self.card_tints,
                None,
                Message::OpenVideo,
                Message::OpenVideoInNewTab,
                Message::OpenChannel,
                Message::CardHoverEnter,
                Message::CardHoverExit,
                Message::ToggleHoverPreviewMute,
                Message::SeekHoverPreview,
                Message::HomeScrolled,
            ),
            ViewMode::Downloads => {
                let mut items: Vec<ui::DownloadItem> = Vec::new();
                for (id, st) in &self.buffer_downloads {
                    if !st.is_complete && st.percent > 0 {
                        items.push(ui::DownloadItem {
                            video_id: id.clone(),
                            title: if !st.title.is_empty() && st.title != *id { st.title.clone() } else { self.find_video_title(id) },
                            percent: st.percent,
                            downloaded_bytes: st.downloaded_bytes,
                            total_bytes: st.total_bytes,
                            speed_bytes_per_sec: st.speed_bytes_per_sec,
                            is_complete: false,
                            cached_at: st.started_at,
                        });
                    }
                }
                items.sort_by(|a, b| a.video_id.cmp(&b.video_id));
                for (id, disk_title, size, cached_at) in &self.cached_videos {
                    if items.iter().any(|i| &i.video_id == id) {
                        continue;
                    }
                    items.push(ui::DownloadItem {
                        video_id: id.clone(),
                        title: if !disk_title.is_empty() && disk_title != id { disk_title.clone() } else { self.find_video_title(id) },
                        percent: 100,
                        downloaded_bytes: *size,
                        total_bytes: *size,
                        speed_bytes_per_sec: 0,
                        is_complete: true,
                        cached_at: *cached_at,
                    });
                }
                for (id, st) in &self.buffer_downloads {
                    if st.is_complete && !items.iter().any(|i| &i.video_id == id) {
                        items.push(ui::DownloadItem {
                            video_id: id.clone(),
                            title: if !st.title.is_empty() && st.title != *id { st.title.clone() } else { self.find_video_title(id) },
                            percent: 100,
                            downloaded_bytes: st.downloaded_bytes,
                            total_bytes: st.total_bytes,
                            speed_bytes_per_sec: 0,
                            is_complete: true,
                            cached_at: st.started_at,
                        });
                    }
                }
                ui::view_downloads(
                    items,
                    self.config.auto_delete_downloads,
                    |period| Message::SetAutoDeletePeriod(period),
                    Message::OpenVideo,
                    Message::DeleteDownloadedVideo,
                )
            }
            ViewMode::Playlists => view_home_grid(
                &self.home_videos,
                &self.thumbnail_cache,
                &self.blurred_thumbnails,
                blur_amount,
                self.window_size.0,
                self.config.card_style,
                self.config.home_columns,
                false,
                hovered_card_state,
                &self.card_tints,
                None,
                Message::OpenVideo,
                Message::OpenVideoInNewTab,
                Message::OpenChannel,
                Message::CardHoverEnter,
                Message::CardHoverExit,
                Message::ToggleHoverPreviewMute,
                Message::SeekHoverPreview,
                Message::HomeScrolled,
            ),
            ViewMode::Watch(_) | ViewMode::VideoFullscreen => {
                let (_, _, col_w, col_h) = if self.is_fullscreen {
                    (0.0, 0.0, self.window_size.0, self.window_size.1)
                } else {
                    Self::calculate_player_geometry(self.window_size.0, self.window_size.1, self.theater_mode, 0.0, self.header_height())
                };
                let viewport_w = col_w as u16;
                let viewport_h = col_h as u16;

                if let Some(details) = &self.watch_details {
                    let is_active_video = self.playing_video_id.as_deref() == Some(&details.video_id);
                    let is_this_video_in_pip = self.pip_window_id.is_some() && is_active_video;
                    let blurred_poster = self.blurred_posters.get(&details.video_id);
                    let sharp_poster_override = self
                        .tab_cached_frames
                        .get(&details.video_id)
                        .or_else(|| {
                            self.tabs
                                .iter()
                                .find(|t| t.video_id == details.video_id && !t.thumbnail_url.is_empty())
                                .and_then(|t| self.thumbnail_cache.get(&t.thumbnail_url))
                        });
                    let buffer_status = self.buffer_downloads.get(&details.video_id).map(|s| (s.percent, s.is_complete, s.downloaded_bytes, s.total_bytes, s.speed_bytes_per_sec));
                    let video_frame = if is_active_video
                        && !is_this_video_in_pip
                        && self.player.as_ref().map(|p| p.is_first_frame_rendered()).unwrap_or(false)
                    {
                        self.player.as_ref().and_then(|p| p.get_current_frame())
                    } else {
                        None
                    };

                    let osd_ref = if is_active_video {
                        &self.osd_state
                    } else {
                        &self.inactive_tab_osd_state
                    };

                    let main_plane_active = !is_pip_active
                        && is_active_video
                        && !is_this_video_in_pip
                        && self.main_window_handles.1 != 0
                        && self
                            .player
                            .as_ref()
                            .is_some_and(|p| p.is_plane_active_on(self.main_window_handles.1));

                    view_watch_page(
                        details,
                        osd_ref,
                        &self.live_messages,
                        &self.playback_queue,
                        self.autoplay_next,
                        &self.thumbnail_cache,
                        &self.blurred_thumbnails,
                        blurred_poster,
                        sharp_poster_override,
                        video_frame,
                        blur_amount,
                        self.theater_mode,
                        self.is_fullscreen,
                        is_this_video_in_pip,
                        main_plane_active,
                        self.description_expanded,
                        self.chat_collapsed,
                        &self.description_content,
                        viewport_w,
                        viewport_h,
                        self.window_size.1,
                        self.config.card_style,
                        Message::VideoHitboxClicked,
                        Message::CloseOsdMenus,
                        Message::PlayPauseToggle,
                        Message::RetryPlayback,
                        Message::Seek,
                        Message::VolumeChanged,
                        Message::ToggleMute,
                        Message::ToggleQualityMenu,
                        Message::SelectQuality,
                        Message::ToggleSaveDefaultQuality,
                        Message::SetPreferredCodec,
                        Message::ToggleAudioMenu,
                        Message::SelectAudioTrack,
                        Message::ToggleSpeedMenu,
                        Message::ChangePlaybackRate,
                        Message::ToggleCaptions,
                        Message::SelectCaptionTrack,
                        Message::TogglePip,
                        Message::ToggleTheater,
                        Message::ToggleFullscreen,
                        Message::ToggleSubscribe,
                        Message::LikeVideo,
                        Message::DislikeVideo,
                        buffer_status,
                        Message::TriggerFullBuffer(details.video_id.clone()),
                        Message::DeleteDownloadedVideo(details.video_id.clone()),
                        Message::OpenVideo,
                        Message::OpenVideoInNewTab,
                        Message::OpenChannel,
                        Message::AddToQueue,
                        Message::RemoveFromQueue,
                        Message::ClearQueue,
                        Message::ToggleAutoplay,
                        Message::OpenUrl,
                        Message::CopyShareUrl,
                        Message::CopyDescription,
                        Message::CopyComment,
                        Message::ToggleDescription,
                        Message::ToggleChat,
                        Message::DescriptionAction,
                        Message::WatchScrolled,
                    )
                } else {
                    container(view_home_grid(
                        &self.home_videos,
                        &self.thumbnail_cache,
                        &self.blurred_thumbnails,
                        blur_amount,
                        self.window_size.0,
                        self.config.card_style,
                        self.config.home_columns,
                        self.is_loading_more_feed,
                        hovered_card_state,
                        &self.card_tints,
                        None,
                        Message::OpenVideo,
                        Message::OpenVideoInNewTab,
                        Message::OpenChannel,
                        Message::CardHoverEnter,
                        Message::CardHoverExit,
                        Message::ToggleHoverPreviewMute,
                        Message::SeekHoverPreview,
                        Message::HomeScrolled,
                    ))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(main_container)
                    .into()
                }
            }
            ViewMode::Channel(_) => {
                if let Some(channel) = &self.channel_details {
                    view_channel_page(
                        channel,
                        self.selected_channel_tab,
                        &self.thumbnail_cache,
                        &self.blurred_thumbnails,
                        blur_amount,
                        self.window_size.0,
                        self.config.card_style,
                        self.config.home_columns,
                        hovered_card_state,
                        &self.card_tints,
                        Message::SelectChannelTab,
                        Message::ToggleSubscribe,
                        Message::OpenVideo,
                        Message::OpenVideoInNewTab,
                        Message::OpenChannel,
                        Message::CardHoverEnter,
                        Message::CardHoverExit,
                        Message::ToggleHoverPreviewMute,
                        Message::SeekHoverPreview,
                    )
                } else {
                    view_home_grid(
                        &self.home_videos,
                        &self.thumbnail_cache,
                        &self.blurred_thumbnails,
                        blur_amount,
                        self.window_size.0,
                        self.config.card_style,
                        self.config.home_columns,
                        false,
                        hovered_card_state,
                        &self.card_tints,
                        None,
                        Message::OpenVideo,
                        Message::OpenVideoInNewTab,
                        Message::OpenChannel,
                        Message::CardHoverEnter,
                        Message::CardHoverExit,
                        Message::ToggleHoverPreviewMute,
                        Message::SeekHoverPreview,
                        Message::HomeScrolled,
                    )
                }
            }
        };

        let is_video_view = matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen);
        let content_with_transition: Element<'_, Message> =
            if !is_video_view && (blur_amount > 0.015 || view_fade > 0.001) {
                // Soft frosted glass structural diffusion layer over grid views
                // during blur/unblur and the short content fade-in.
                let blur_alpha = (blur_amount * 0.45).clamp(0.0, 0.55);
                // Background-colored veils compose multiplicatively.
                let alpha = 1.0 - (1.0 - blur_alpha) * (1.0 - view_fade);
                let fade_veil = container(iced::widget::Space::with_width(Length::Fill).height(Length::Fill))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_t| container::Style {
                        background: Some(
                            iced::Color {
                                a: alpha,
                                ..COLOR_BG
                            }
                            .into(),
                        ),
                        ..container::Style::default()
                    });
                stack![content, fade_veil]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else {
                content
            };

        let clipped_content = container(content_with_transition)
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true);

        let is_showing_playing_video = match &self.current_view {
            ViewMode::VideoFullscreen => true,
            ViewMode::Watch(vid) => self.playing_video_id.as_deref() == Some(vid.as_str()),
            _ => false,
        };
        let plane_active = !is_pip_active
            && is_showing_playing_video
            && self.main_window_handles.1 != 0
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.is_plane_active_on(self.main_window_handles.1));
        let base_view: Element<'_, Message> = match &self.current_view {
            ViewMode::Watch(_) if !is_pip_active && self.watch_details.is_some() => {
                container(
                    stack![
                        iced::widget::column![
                            iced::widget::Space::with_height(Length::Fixed(self.header_height())),
                            clipped_content
                        ]
                        .width(Length::Fill)
                        .height(Length::Fill),
                        header,
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .style(if plane_active {
                    transparent_player_container
                } else {
                    main_container
                })
                .into()
            }
            ViewMode::VideoFullscreen if !is_pip_active => {
                container(clipped_content)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(if plane_active {
                        transparent_player_container
                    } else {
                        main_container
                    })
                    .into()
            }
            _ => {
                container(
                    stack![
                        iced::widget::column![
                            iced::widget::Space::with_height(Length::Fixed(self.header_height())),
                            clipped_content
                        ]
                        .width(Length::Fill)
                        .height(Length::Fill),
                        header,
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .style(main_container)
                .into()
            }
        };

        let mut layers: Vec<Element<'_, Message>> = Vec::new();
        // Keep this layer in the tree for every video view, even when the
        // plane is inactive: inserting/removing stack children while the user
        // scrolls can reset the scrollable state and jump back to the player.
        if matches!(
            self.current_view,
            ViewMode::Watch(_) | ViewMode::VideoFullscreen
        ) {
            let hole = if plane_active {
                let player_rect = if matches!(self.current_view, ViewMode::VideoFullscreen) {
                    (0.0, 0.0, self.window_size.0, self.window_size.1)
                } else {
                    self.get_windowed_player_rect()
                };
                self.get_fitted_video_hole(player_rect)
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };
            layers.push(ui::player_backdrop(hole));
        }
        layers.push(base_view);

        if self.show_account_switcher {
            let win_controls_w = if self.config.custom_titlebar {
                if self.is_maximized {
                    8.0 + 44.0 + 44.0 + 46.0
                } else {
                    8.0 + 40.0 + 40.0 + 40.0 + 4.0 + 8.0
                }
            } else {
                14.0
            };
            let anchor_right = (self.window_size.0 - win_controls_w - 40.0).max(0.0);
            let active_authenticated = self
                .auth_session
                .try_read()
                .map(|session| session.is_authenticated())
                .unwrap_or(false);
            layers.push(ui::view_account_dropdown(
                &self.accounts_manifest.accounts,
                &self.accounts_manifest.active,
                active_authenticated,
                &self.logged_in_accounts,
                &self.account_avatar_handles,
                anchor_right,
                self.header_height() + 6.0,
                |id| Message::SwitchAccount(id),
                |id| Message::RequestDeleteAccount(id),
                Message::OpenLogin,
                Message::AddAccount,
                Message::LogoutAccount,
                Message::OpenSettings,
                Message::ToggleAccountSwitcher,
            ));
        }

        if let Some((_, name)) = &self.pending_account_delete {
            layers.push(ui::view_delete_account_confirm(
                name,
                Message::ConfirmDeleteAccount,
                Message::CancelDeleteAccount,
            ));
        }

        if self.session_expired {
            let banner = container(
                row![
                    text("Tu sesión de YouTube expiró. Iniciá sesión desde tu perfil (arriba a la derecha).")
                        .size(13)
                        .color(COLOR_TEXT_PRIMARY),
                    Space::with_width(Length::Fill),
                    iced::widget::button(text("Iniciar sesión").size(12))
                        .style(primary_button)
                        .padding([6, 14])
                        .on_press(Message::OpenLogin),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 16])
            .style(|_t| container::Style {
                background: Some(iced::Color::from_rgb8(0x3a, 0x24, 0x12).into()),
                border: iced::border::rounded(10)
                    .color(iced::Color::from_rgb8(0xd9, 0x8b, 0x2b))
                    .width(1.0),
                ..container::Style::default()
            });
            layers.push(
                column![
                    Space::with_height(Length::Fixed(self.header_height())),
                    banner,
                    Space::with_height(Length::Fill),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            );
        }

        if let Some(st) = &self.toast_state {
            let elapsed = st.created_at.elapsed().as_secs_f32();
            let is_vol = matches!(st.icon, ToastIcon::VolumeHigh | ToastIcon::VolumeLow | ToastIcon::VolumeMute);
            let max_duration = if is_vol { 1.4 } else { 2.5 };
            if elapsed < max_duration {
                let fade_out = 0.3;
                let alpha = if elapsed > max_duration - fade_out {
                    ((max_duration - elapsed) / fade_out).clamp(0.0, 1.0)
                } else if elapsed < 0.15 {
                    (elapsed / 0.15).clamp(0.0, 1.0)
                } else {
                    1.0
                };

                let icon_el: Element<'_, Message> = match st.icon {
                    ToastIcon::VolumeHigh => ui::icons::icon_volume(16.0),
                    ToastIcon::VolumeLow => ui::icons::icon_volume_low(16.0),
                    ToastIcon::VolumeMute => ui::icons::icon_volume_mute(16.0),
                    ToastIcon::Check => ui::icons::icon_check_circle(16.0),
                    ToastIcon::None => Space::with_width(Length::Fixed(0.0)).into(),
                };

                let has_icon = st.icon != ToastIcon::None;
                let toast_widget = container(
                    row![
                        icon_el,
                        text(st.text.clone())
                            .size(13)
                            .color(COLOR_TEXT_PRIMARY),
                    ]
                    .spacing(if has_icon { 8 } else { 0 })
                    .align_y(Alignment::Center),
                )
                .padding([10, 18])
                .style(move |_t| container::Style {
                    background: Some(iced::Color::from_rgba(0.12, 0.12, 0.14, 0.95 * alpha).into()),
                    border: iced::border::rounded(20)
                        .color(iced::Color::from_rgba(0.35, 0.35, 0.38, alpha))
                        .width(1.0),
                    shadow: iced::Shadow {
                        color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.45 * alpha),
                        offset: iced::Vector::new(0.0, 4.0),
                        blur_radius: 12.0,
                    },
                    ..container::Style::default()
                });

                let toast_overlay = container(
                    column![
                        Space::with_height(Length::Fill),
                        row![
                            Space::with_width(Length::Fill),
                            toast_widget,
                            Space::with_width(Length::Fill),
                        ],
                        Space::with_height(Length::Fixed(32.0)),
                    ]
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .into();

                layers.push(toast_overlay);
            }
        }

        if let Some((hov_idx, hov_inst)) = self.hovered_tab {
            let elapsed_ms = hov_inst.elapsed().as_millis();
            if elapsed_ms >= 220 && hov_idx < self.tabs.len() {
                let tab = &self.tabs[hov_idx];
                let is_playing_this = is_video_playing
                    && !tab.video_id.is_empty()
                    && self.playing_video_id.as_deref() == Some(&tab.video_id);
                let is_buffer_complete = self
                    .buffer_downloads
                    .get(&tab.video_id)
                    .map(|b| b.is_complete)
                    .unwrap_or(false);

                let cursor_x = self.last_cursor_pos.map(|p| p.x).unwrap_or(self.window_size.0 / 2.0);
                let tooltip_w = 320.0_f32;
                let clamp_x = (cursor_x - tooltip_w / 2.0).clamp(16.0, (self.window_size.0 - tooltip_w - 16.0).max(16.0));
                let alpha = ((elapsed_ms - 220) as f32 / 120.0).clamp(0.0, 1.0);

                let mut card_col = column![].spacing(4);

                if is_playing_this {
                    card_col = card_col.push(
                        row![
                            icon_play(10.0),
                            text("En reproducción activa")
                                .size(11)
                                .color(COLOR_ACCENT_RED)
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    );
                } else if is_buffer_complete {
                    card_col = card_col.push(
                        row![
                            icon_check_circle(10.0),
                            text("Buffer completo en disco")
                                .size(11)
                                .color(iced::Color::from_rgb8(0x44, 0xcc, 0x44))
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    );
                }

                let full_title = if tab.title.is_empty() { "Nueva pestaña" } else { &tab.title };
                card_col = card_col.push(
                    text(full_title)
                        .size(12.5)
                        .color(COLOR_TEXT_PRIMARY)
                        .wrapping(text::Wrapping::Word),
                );

                if !tab.channel_name.is_empty() {
                    card_col = card_col.push(
                        text(&tab.channel_name)
                            .size(11)
                            .color(COLOR_TEXT_SECONDARY),
                    );
                }

                let tooltip_box = container(card_col)
                    .width(Length::Fixed(tooltip_w))
                    .padding([8, 12])
                    .style(move |_t| container::Style {
                        background: Some(iced::Color::from_rgba(0.12, 0.12, 0.15, 0.96 * alpha).into()),
                        border: iced::border::rounded(8)
                            .color(iced::Color::from_rgba(0.35, 0.35, 0.40, 0.8 * alpha))
                            .width(1.0),
                        shadow: iced::Shadow {
                            color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.5 * alpha),
                            offset: iced::Vector::new(0.0, 4.0),
                            blur_radius: 12.0,
                        },
                        ..container::Style::default()
                    });

                let tooltip_overlay = container(
                    column![
                        Space::with_height(Length::Fixed(self.header_height())),
                        row![
                            Space::with_width(Length::Fixed(clamp_x)),
                            tooltip_box,
                            Space::with_width(Length::Fill),
                        ],
                    ]
                )
                .width(Length::Fill)
                .height(Length::Fill);

                layers.push(tooltip_overlay.into());
            }
        }

        if self.show_suggestions && !self.suggestions.is_empty() {
            layers.push(view_suggestions_overlay(
                &self.suggestions,
                search_bar_w,
                self.header_height(),
                Message::SelectSuggestion,
            ));
        }

        if self.show_auth_modal {
            layers.push(view_auth_modal(
                self.selected_settings_tab,
                Message::SelectSettingsCategory,
                &self.auth_cookie_input,
                &self.auth_status,
                self.user_display_name.as_deref(),
                self.user_avatar_handle.as_ref(),
                self.config.preferred_resolution,
                self.config.preferred_codec,
                self.config.preferred_audio_lang,
                self.config.card_style,
                self.config.home_columns,
                self.config.theme,
                self.config.custom_titlebar,
                self.config.tab_two_rows,
                self.config.show_subscriptions_sidebar,
                self.config.incognito_mode,
                self.config.auto_pip_on_unfocus,
                self.config.full_buffer_tabs,
                self.config.close_to_tray,
                self.config.max_cache_size_bytes,
                self.current_cache_size_bytes,
                Message::CookieInputChanged,
                Message::SaveRawCookie,
                Message::OpenBrowserLogin,
                Message::SyncBrowserSession,
                Message::ImportFirefoxCookies,
                Message::ImportChromeCookies,
                Message::Logout,
                Message::OpenSubscriptions,
                Message::OpenHistory,
                Message::OpenPlaylists,
                Message::SetPreferredResolution,
                Message::SetPreferredCodec,
                Message::SetPreferredAudioLanguage,
                Message::SetCardStyle,
                Message::SetHomeColumns,
                Message::SetAppTheme,
                Message::ToggleCustomTitlebar,
                Message::ToggleTabTwoRows,
                Message::ToggleSubscriptionsSidebar,
                Message::ToggleIncognito,
                Message::ToggleAutoPipOnUnfocus,
                Message::ToggleFullBufferTabs,
                Message::ToggleCloseToTray,
                Message::SetCacheLimitIndex,
                Message::ClearCache,
                Message::NoOp,
                Message::CloseSettings,
                self.settings_modal_anim
                    .map(|t| (t.elapsed().as_secs_f32() / 0.22).clamp(0.0, 1.0))
                    .unwrap_or(1.0),
                self.window_size.0,
                self.window_size.1,
                self.header_height(),
            ));
        }

        // Native compositor-driven edge/corner resize handles when CSD custom titlebar is active and window is restored
        if self.config.custom_titlebar && !self.is_maximized && !self.is_fullscreen && !is_pip_active {
            let border_sz = 5.0;
            let corner_sz = 12.0;

            let right_h: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fixed(border_sz), Length::Fill))
                    .interaction(iced::mouse::Interaction::ResizingHorizontally)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::Right)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .into();

            let left_h: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fixed(border_sz), Length::Fill))
                    .interaction(iced::mouse::Interaction::ResizingHorizontally)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::Left)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .into();

            let bottom_h: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fill, Length::Fixed(border_sz)))
                    .interaction(iced::mouse::Interaction::ResizingVertically)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::Bottom)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(iced::alignment::Vertical::Bottom)
            .into();

            let top_h: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fill, Length::Fixed(border_sz)))
                    .interaction(iced::mouse::Interaction::ResizingVertically)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::Top)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(iced::alignment::Vertical::Top)
            .into();

            let br_c: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fixed(corner_sz), Length::Fixed(corner_sz)))
                    .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::BottomRight)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .into();

            let bl_c: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fixed(corner_sz), Length::Fixed(corner_sz)))
                    .interaction(iced::mouse::Interaction::ResizingDiagonallyUp)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::BottomLeft)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .align_y(iced::alignment::Vertical::Bottom)
            .into();

            let tr_c: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fixed(corner_sz), Length::Fixed(corner_sz)))
                    .interaction(iced::mouse::Interaction::ResizingDiagonallyUp)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::TopRight)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Top)
            .into();

            let tl_c: Element<'_, Message> = container(
                iced::widget::mouse_area(Space::new(Length::Fixed(corner_sz), Length::Fixed(corner_sz)))
                    .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
                    .on_press(Message::StartMainWindowResize(PipResizeEdge::TopLeft)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .align_y(iced::alignment::Vertical::Top)
            .into();

            layers.push(right_h);
            layers.push(left_h);
            layers.push(bottom_h);
            layers.push(top_h);
            layers.push(br_c);
            layers.push(bl_c);
            layers.push(tr_c);
            layers.push(tl_c);
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let is_pip = self.pip_window_id.is_some();
        let is_watching = matches!(self.current_view, ViewMode::Watch(_) | ViewMode::VideoFullscreen) || is_pip;
        let is_transitioning = self.view_transition_start.is_some();

        let mut subs = Vec::new();
        // Filter Winit/Wayland events at the subscription boundary so irrelevant events
        // (WheelScrolled, KeyReleased, ModifiersChanged) never trigger view() rebuilds!
        subs.push(iced::event::listen_with(|event, status, window_id| {
            match event {
                iced::Event::Window(
                    iced::window::Event::Resized(_)
                    | iced::window::Event::Moved(_)
                    | iced::window::Event::Closed
                    | iced::window::Event::CloseRequested
                    | iced::window::Event::Focused
                    | iced::window::Event::Unfocused,
                ) => Some(Message::EventOccurred(event, window_id)),
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { ref key, modifiers, .. }) => {
                    let is_playback_shortcut = match key {
                        iced::keyboard::Key::Named(
                            iced::keyboard::key::Named::Space
                            | iced::keyboard::key::Named::ArrowLeft
                            | iced::keyboard::key::Named::ArrowRight
                            | iced::keyboard::key::Named::ArrowUp
                            | iced::keyboard::key::Named::ArrowDown
                            | iced::keyboard::key::Named::Escape,
                        ) => true,
                        iced::keyboard::Key::Character(c) => matches!(
                            c.as_str(),
                            "k" | "K" | "j" | "J" | "l" | "L" | "m" | "M" | "t" | "T" | "c" | "C" | "f" | "F" | "i" | "I" | "p" | "P"
                        ),
                        _ => false,
                    };

                    if status == iced::event::Status::Ignored
                        || modifiers.control()
                        || modifiers.command()
                        || is_playback_shortcut
                    {
                        Some(Message::EventOccurred(event, window_id))
                    } else {
                        None
                    }
                }
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(_)) => {
                    Some(Message::EventOccurred(event, window_id))
                }
                iced::Event::Keyboard(iced::keyboard::Event::KeyReleased { .. }) => {
                    Some(Message::EventOccurred(event, window_id))
                }
                iced::Event::Mouse(
                    iced::mouse::Event::ButtonPressed(_)
                    | iced::mouse::Event::ButtonReleased(_)
                    | iced::mouse::Event::CursorEntered
                    | iced::mouse::Event::CursorLeft,
                ) => Some(Message::EventOccurred(event, window_id)),
                iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) => {
                    Some(Message::EventOccurred(event, window_id))
                }
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { .. }) => {
                    static LAST_MOUSE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                    let now_ms = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
                    let prev_ms = LAST_MOUSE_MS.load(std::sync::atomic::Ordering::Relaxed);
                    if now_ms.saturating_sub(prev_ms) >= 16 {
                        LAST_MOUSE_MS.store(now_ms, std::sync::atomic::Ordering::Relaxed);
                        Some(Message::EventOccurred(event, window_id))
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }));

        let has_ripple = self.osd_state.play_pause_anim
            .map(|(s, _)| s.elapsed().as_secs_f32() < 0.50)
            .unwrap_or(false);
        let has_seek_anim = self.osd_state.seek_anim
            .map(|a| a.last_tap_time.elapsed().as_secs_f32() < 0.65)
            .unwrap_or(false);
        let is_fs_anim = self.fullscreen_anim.is_some();
        let is_loading_buffer = is_watching
            && (!self.osd_state.first_frame_rendered || self.osd_state.is_buffering)
            && !self.osd_state.has_playback_error;
        let has_toast = self.toast_state
            .as_ref()
            .map(|st| {
                let max_d = if matches!(st.icon, ToastIcon::VolumeHigh | ToastIcon::VolumeLow | ToastIcon::VolumeMute) { 1.4 } else { 2.5 };
                st.created_at.elapsed().as_secs_f32() < max_d
            })
            .unwrap_or(false);
        let has_tab_shake = self.tab_shake_anim
            .map(|(_, t)| t.elapsed().as_secs_f32() < 0.6)
            .unwrap_or(false);
        let has_tab_open = self.tab_opened_anim
            .map(|(_, t)| t.elapsed().as_secs_f32() < 0.25)
            .unwrap_or(false);

        let is_window_visible = !self.is_window_minimized && !self.is_window_hidden;
        let is_view_fading = self.view_fade_start.is_some();
        let is_video_active = is_watching && (is_window_visible || is_pip);

        if is_video_active {
            // Frame-driven presentation: stay continuously subscribed while video is playing on-screen
            // or in PiP so transient UI animations never drop or recreate the FRAME_NOTIFY stream.
            subs.push(Subscription::run(frame_ready_stream));
        }

        let is_tab_hover_animating = self.hovered_tab
            .map(|(_, t)| t.elapsed().as_millis() < 360)
            .unwrap_or(false);
        let is_search_animating = self.search_anim
            .map(|(_, _, t, dur)| t.elapsed().as_secs_f32() < dur)
            .unwrap_or(false);
        let is_profile_animating = self.profile_anim
            .map(|(_, _, t, dur)| t.elapsed().as_secs_f32() < dur)
            .unwrap_or(false);
        let is_settings_modal_animating = self.show_auth_modal
            && self
                .settings_modal_anim
                .map(|t| t.elapsed().as_secs_f32() < 0.24)
                .unwrap_or(false);
        let target_glow = if self.search_input_focused { 1.0 } else { 0.0 };
        let is_search_glow_animating = (self.search_focus_glow - target_glow).abs() > 0.005;

        let tab_rows_target = if self.tab_second_row_wanted() { 1.0 } else { 0.0 };
        let is_tab_rows_animating = (self.tab_two_rows_progress - tab_rows_target).abs() > 0.001;
        let is_card_hover_animating = if self.hovered_card_id.is_some() {
            self.hover_anim_progress < 1.0
        } else {
            self.hover_anim_progress > 0.0
        };
        let is_hover_preview_waiting = self.hovered_card_id.as_deref().is_some_and(|vid| {
            matches!(self.current_view, ViewMode::Home)
                && self.hover_preview_requested_id.as_deref() != Some(vid)
                && self.hover_started_at.is_some()
        });
        let is_card_hover_active = is_card_hover_animating
            || is_hover_preview_waiting
            || self.hover_preview_player.is_some();

        let has_active_animation = is_transitioning
            || is_view_fading
            || has_ripple
            || has_seek_anim
            || is_fs_anim
            || is_loading_buffer
            || has_toast
            || has_tab_shake
            || has_tab_open
            || is_tab_hover_animating
            || is_search_animating
            || is_profile_animating
            || is_settings_modal_animating
            || is_search_glow_animating
            || is_tab_rows_animating
            || is_card_hover_active;

        let has_playing_tab_glow = self.osd_state.is_playing
            && self.playing_video_id.is_some()
            && is_window_visible
            && self.is_window_focused
            && !self.is_fullscreen
            && self.power_profile == PowerProfile::Ac;

        if has_active_animation && ((is_window_visible && self.is_window_focused) || is_pip) {
            let anim_ms = match self.power_profile {
                PowerProfile::Battery => 33, // ~30 FPS UI animations on battery
                PowerProfile::Ac => 16,      // ~60 FPS UI animations on AC
            };
            subs.push(iced::time::every(Duration::from_millis(anim_ms)).map(|_| Message::Tick));
        } else if has_playing_tab_glow {
            // ~15 FPS cadence on AC for perimeter glow (avoids constant 31 FPS full-window wgpu redraws)
            subs.push(iced::time::every(Duration::from_millis(66)).map(|_| Message::Tick));
        } else if is_watching || self.osd_state.is_playing {
            let tick_rate = if !is_window_visible && !is_pip {
                Duration::from_secs(2)
            } else if !self.is_window_focused && !is_pip {
                Duration::from_secs(1)
            } else {
                match self.power_profile {
                    PowerProfile::Battery => Duration::from_millis(400),
                    PowerProfile::Ac => Duration::from_millis(250),
                }
            };
            subs.push(iced::time::every(tick_rate).map(|_| Message::Tick));
        }

        subs.push(Subscription::run(ipc_url_stream));
        subs.push(Subscription::run(tray_action_stream));

        Subscription::batch(subs)
    }

    pub fn theme(&self, _id: Id) -> iced::Theme {
        iced::Theme::Dark
    }

    pub fn style(&self, _theme: &iced::Theme) -> iced::daemon::Appearance {
        let is_pip = self.pip_window_id.is_some();
        let is_showing_playing_video = match &self.current_view {
            ViewMode::VideoFullscreen => true,
            ViewMode::Watch(vid) => self.playing_video_id.as_deref() == Some(vid.as_str()),
            _ => false,
        };
        let main_plane = !is_pip
            && is_showing_playing_video
            && self.main_window_handles.1 != 0
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.is_plane_active_on(self.main_window_handles.1));
        let pip_plane = is_pip
            && self.pip_surface_handle != 0
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.is_plane_active_on(self.pip_surface_handle));
        iced::daemon::Appearance {
            // The native video plane lives below the window surface, so the
            // player hole must be transparent for it to show through.
            background_color: if main_plane || pip_plane {
                iced::Color::TRANSPARENT
            } else {
                ui::theme::color_bg()
            },
            text_color: COLOR_TEXT_PRIMARY,
        }
    }
}

fn window_state_path() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    Some(home.join(".config/mitub/window_state.json"))
}

fn load_window_state() -> ((f32, f32), bool) {
    if let Some(path) = window_state_path() {
        if let Ok(data) = fs::read_to_string(path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&data) {
                let w = val.get("width").and_then(|v| v.as_f64()).unwrap_or(1280.0) as f32;
                let h = val.get("height").and_then(|v| v.as_f64()).unwrap_or(720.0) as f32;
                let max = val.get("maximized").and_then(|v| v.as_bool()).unwrap_or_else(|| {
                    w >= 1900.0 && h >= 1000.0
                });
                return ((w.clamp(600.0, 7680.0), h.clamp(400.0, 4320.0)), max);
            }
        }
    }
    ((1280.0, 720.0), false)
}

fn save_window_state(width: f32, height: f32, maximized: bool) {
    if width < 600.0 || height < 400.0 {
        return;
    }
    if let Some(path) = window_state_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let data = serde_json::json!({
            "width": width,
            "height": height,
            "maximized": maximized
        });
        let _ = fs::write(path, data.to_string());
    }
}

fn load_app_icon() -> Option<window::Icon> {
    let icon_bytes = include_bytes!("../assets/icon.png");
    if let Ok(img) = image_crate::load_from_memory(icon_bytes) {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        window::icon::from_rgba(rgba.into_raw(), w, h).ok()
    } else {
        None
    }
}

// Renamed alias to avoid confusion with iced::widget::image
use ::image as image_crate;

#[cfg(target_os = "linux")]
fn ensure_desktop_integration() {
    let Some(data_dir) = dirs::data_local_dir() else { return };
    let apps_dir = data_dir.join("applications");
    let icons_base = data_dir.join("icons/hicolor");
    let pixmaps_dir = data_dir.join("pixmaps");

    let _ = fs::create_dir_all(&apps_dir);
    let _ = fs::create_dir_all(&pixmaps_dir);

    // Clean up obsolete .desktop files from previous renames
    let _ = fs::remove_file(apps_dir.join("mitub.desktop"));
    let _ = fs::remove_file(apps_dir.join("oxide-tube.desktop"));

    let desktop_content = "\
[Desktop Entry]
Categories=AudioVideo;Video;Player;Network;
Comment=Cliente Nativo de YouTube en 100% Rust (Zero-Copy Wayland + libmpv + iced)
Exec=tube-oxide %u
Icon=tube-oxide
Keywords=youtube;video;streaming;media;wayland;oxide;tube;
Name=Tube-oxide
NoDisplay=false
MimeType=x-scheme-handler/vnd.youtube;x-scheme-handler/youtube;video/x-youtube;
StartupNotify=true
StartupWMClass=tube-oxide
Terminal=false
Type=Application
";
    let _ = fs::write(apps_dir.join("tube-oxide.desktop"), desktop_content);

    let icon_bytes = include_bytes!("../assets/icon.png");
    let _ = fs::write(pixmaps_dir.join("tube-oxide.png"), icon_bytes);
    let _ = fs::write(pixmaps_dir.join("mitub.png"), icon_bytes);
    let _ = fs::write(pixmaps_dir.join("oxide-tube.png"), icon_bytes);

    if let Ok(img) = image_crate::load_from_memory(icon_bytes) {
        let resolutions: &[(u32, &str)] = &[
            (16, "16x16"),
            (32, "32x32"),
            (48, "48x48"),
            (64, "64x64"),
            (128, "128x128"),
            (256, "256x256"),
            (512, "512x512"),
        ];
        for (dim, folder) in resolutions {
            let dir = icons_base.join(folder).join("apps");
            let _ = fs::create_dir_all(&dir);
            let resized = img.resize_exact(*dim, *dim, image_crate::imageops::FilterType::Lanczos3);
            let target_tube = dir.join("tube-oxide.png");
            let target_mitub = dir.join("mitub.png");
            let target_oxide = dir.join("oxide-tube.png");
            if resized.save(&target_tube).is_ok() {
                let _ = fs::copy(&target_tube, &target_mitub);
                let _ = fs::copy(&target_tube, &target_oxide);
            }
        }
        let scalable_dir = icons_base.join("scalable/apps");
        let _ = fs::create_dir_all(&scalable_dir);
        let _ = fs::write(scalable_dir.join("tube-oxide.png"), icon_bytes);
        let _ = fs::write(scalable_dir.join("mitub.png"), icon_bytes);
        let _ = fs::write(scalable_dir.join("oxide-tube.png"), icon_bytes);
    }

    if let Some(cache_dir) = dirs::cache_dir() {
        let _ = fs::remove_file(cache_dir.join("icon-cache.kcache"));
    }

    // Refresh system caches asynchronously without blocking UI
    std::thread::spawn(move || {
        let _ = std::process::Command::new("update-desktop-database").arg(&apps_dir).output();
        let _ = std::process::Command::new("gtk-update-icon-cache").arg("-f").arg("-t").arg(&icons_base).output();
        let _ = std::process::Command::new("kbuildsycoca6").arg("--noincremental").output();
    });
}

fn open_external_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x08000000)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn main() -> iced::Result {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_NAME, b"Tube-oxide\0".as_ptr() as *const libc::c_char);
    }

    #[cfg(target_os = "linux")]
    ensure_desktop_integration();

    // Check if an argument (e.g. YouTube URL or RESTORE) was passed and an existing instance is already running
    let arg = std::env::args().nth(1).unwrap_or_else(|| "RESTORE".to_string());
    let fresh_instance = std::env::var_os("MITUB_NEW_INSTANCE").is_some();
    if !fresh_instance && try_send_to_existing_instance(&arg) {
        println!("[Tube-oxide IPC] Sent command/URL to existing instance successfully: {arg}");
        return Ok(());
    }

    // 1. Hardware video acceleration environment setup
    std::env::set_var("GST_VAAPI_ALL_DRIVERS", "1");

    // 2. Bound Tokio runtime worker threads to 4 to eliminate excess thread-local mimalloc arenas
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        std::env::set_var("TOKIO_WORKER_THREADS", "4");
    }

    // 3. Configure mimalloc to immediately return free pages to Linux kernel via MADV_DONTNEED
    power_manager::configure_allocator_low_memory();

    // 4. Default to OpenGL/GLES backend for wgpu if not explicitly overridden.
    // The native Wayland video plane needs an alpha-capable swapchain, which
    // the OpenGL backend does not provide; Vulkan does.
    if std::env::var_os("WGPU_BACKEND").is_none() {
        let native_plane = std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var("MITUB_NATIVE_PLANE")
                .map(|value| value != "0")
                .unwrap_or(true);
        std::env::set_var("WGPU_BACKEND", if native_plane { "vulkan" } else { "gl" });
    }

    println!("[Tube-oxide] Starting Native YouTube Client (100% Rust + libmpv + iced)");

    iced::daemon(MitubApp::title, MitubApp::update, MitubApp::view)
        .subscription(MitubApp::subscription)
        .theme(MitubApp::theme)
        .style(MitubApp::style)
        .run_with(MitubApp::new)
}
