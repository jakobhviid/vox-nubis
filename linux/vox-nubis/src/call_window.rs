//! The call window (DESIGN.md, "The call window"): a tile per participant and the controls, beside the chat.
//!
//! The call itself is `vox-call`'s; the microphone, speakers and camera are GStreamer's (`vox_linux::media`), on a
//! thread of their own that moves 10 ms frames between them and the call, so the window never carries audio.
//!
//! Starting or joining a call, the sheet before joining comes first (`prejoin`): the preview, the devices, joining
//! muted or with the camera off, and the recording's consent where the conversation asks for it. Answering a call
//! that rings joins at once, unless the consent is asked.
//!
//! The call basics from Teams are the core's (`vox_core::call_basics`): "You are muted" as a toast with Unmute when
//! the muted microphone hears speech for a while, raised hands numbered in the order raised, and push to talk on Space.
//!
//! The call kept in reach while out of sight (`vox_core::mini_call`; DESIGN.md, "Compact View"): the Compact View,
//! from the header's button and by itself while this client shares, is the window made small with one tile, its
//! controls over it on hover and one's own state at its top (`compact`); a global key mutes from anywhere while the
//! call runs, where the desktop has the GlobalShortcuts portal (`vox_linux::shortcuts`).
//!
//! The microphone, speakers and camera can be changed during the call (the menus beside the microphone's and the
//! camera's buttons): only that device's pipeline starts again, and the call goes on. The camera is scaled to the
//! height sent and keeps its own shape; a camera of another shape gives the encoder a new size, which it takes
//! without anything negotiated again. The choice is the one Preferences keeps, so the next call starts with it.
//!
//! The tiles' layout is the core's (`vox_core::call_layout`): the conversation's picture while nobody else is in the
//! call, one other filling the stage, then the grid (pages of sixteen) or the speaker view, as chosen in the header
//! and remembered per conversation; a shared screen, or a tile clicked, on the stage with the others in a strip at
//! its side or below it. Each tile has a menu (pin for oneself, a share in a window of its own). Who speaks comes
//! from the speaking the call reports anyway, so the layout costs no audio work. Through the HPB each tile asks the
//! media server for the video layer its size needs, and none while it is not shown. Reactions float up over the
//! stage, sent and received, for a few seconds.

use vox_core::talk_api::IntentTicket;
use crate::tasks;
use crate::window::{Session, Window};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vox_call::audio::{EchoCancellation, Processing};
use vox_call::call::{Call, CallEvent, CallOptions, Participant, Receive};
use vox_call::controller::PeerKey;
use vox_core::call_basics::{self, HandToast, MutedNotice, PushToTalk, Recording, RaisedHands};
use vox_core::call_layout::{self, Arrangement, LayoutChoice, LayoutState, StripPlacement, StripSide, TileAction, TileKind};
use vox_core::calls::Generation;
use vox_core::talk_api::conversations::Conversation;
use vox_linux::media::DeviceKind;
use vox_core::i18n::{fill, to_translate, tr};
use vox_core::mini_call::{self, Badges, Ending, Heard, Phase};

/// The latest call's video, for the About window's debug information: the codecs it offered, then a line per stream
/// with its codec and what encodes or decodes it.
static CALL_VIDEO: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// [`CALL_VIDEO`] as text, a line each; empty before any call.
pub fn call_video() -> String {
    CALL_VIDEO.lock().map(|lines| lines.values().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

fn note_call_video(key: String, line: String) {
    if let Ok(mut lines) = CALL_VIDEO.lock() {
        lines.insert(key, line);
    }
}

/// One's own tile's key, beside the others' (their session ids, and `screen:` and a session id for a share).
const OWN: &str = "own";

/// The window's size before the Compact View, to go back to.
#[derive(Clone, Copy)]
struct SavedSize {
    width: i32,
    height: i32,
    maximized: bool,
    fullscreen: bool,
}

/// The room kept free of the full view's size on each axis of its monitor, for a top bar or a dock: GDK knows a
/// monitor's size on Wayland but not its work area (GNOME's top bar, Ubuntu's dock).
const SCREEN_ROOM: i32 = 64;

impl SavedSize {
    /// The size to go back to, made to fit `monitor` (width, height, in its logical pixels) less [`SCREEN_ROOM`]: a
    /// size from a larger monitor, or one that filled this one, would grow past its edges, as the window grows from
    /// where the compact one is and an app on Wayland cannot place it.
    fn fitting(self, monitor: (i32, i32)) -> (i32, i32) {
        let (width, height) = ((monitor.0 - SCREEN_ROOM).max(crate::compact::WIDTH), (monitor.1 - SCREEN_ROOM).max(crate::compact::HEIGHT));
        (self.width.min(width), self.height.min(height))
    }
}

/// How far one's own corner tile sits from the stage's sides.
const CORNER_MARGIN_X: f64 = 20.0;
const CORNER_MARGIN_Y: f64 = 12.0;

/// Where a tile goes in the stage.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Grid,
    /// The speaker view's large tile.
    Main,
    /// The speaker view's strip.
    Strip,
    /// Over the stage, in a corner (one's own).
    Corner,
}

struct Tile {
    key: String,
    frame: gtk::Box,
    /// Drawn over the tile without being measured, so a picture's own size never sizes the tile: the layout does.
    picture: gtk::Picture,
    avatar: adw::Avatar,
    name: gtk::Label,
    /// The name's pill at the tile's foot, with the microphone, the hand and the pin: lifted where the controls over
    /// video would cover it (`CallWindow::lift_names`).
    label: gtk::Box,
    muted: gtk::Image,
    hand: gtk::Image,
    /// The hand's place in the order raised.
    hand_number: gtk::Label,
    /// Shown while the tile is pinned.
    pin: gtk::Image,
    /// The tile's menu, in its corner while the pointer is over it, and on a right click or a long press.
    menu: gtk::MenuButton,
    /// Speaking now, and when they last started (`CallWindow::now_ms`).
    speaking: std::cell::Cell<bool>,
    last_spoke: std::cell::Cell<Option<u64>>,
    /// The user whose picture the avatar shows, once fetched.
    user: RefCell<String>,
    /// Whether their camera is on, as they tell: off, the avatar shows, whatever frames still come (a camera
    /// turned off in Talk's web client still sends a black one about every second).
    camera_on: std::cell::Cell<bool>,
}

/// What a tile's menu item does, given the tile's key.
type TileHandler = fn(&Rc<CallWindow>, &str);

/// A device changed during the call, for the media thread.
enum AudioSwitch {
    Microphone(Option<String>),
    Speakers(Option<String>),
}

pub struct CallWindow {
    window: adw::Window,
    grid: gtk::FlowBox,
    /// The stage: the grid of the others' tiles, or while nobody else is in the call the conversation's picture.
    stage: gtk::Stack,
    waiting_avatar: adw::Avatar,
    /// One's own tile in a corner, over the others', while the call has at most one other tile (`arrange`). Its size
    /// follows the window (the breakpoints).
    corner: gtk::Box,
    /// A narrow window: the grid stacks its tiles one to a line.
    narrow: std::cell::Cell<bool>,
    /// The stage's size (with the strip), and where the strip is now.
    stage_size: std::cell::Cell<(f64, f64)>,
    strip_side: std::cell::Cell<Option<StripSide>>,
    /// The stage with what floats over it (one's own corner tile, reactions), to place the corner tile in.
    stage_overlay: gtk::Overlay,
    /// The corner tile's height, by the window's width (the breakpoints), and the camera's shape, which its width
    /// follows, so one's own picture is never cut or squashed.
    corner_height: std::cell::Cell<i32>,
    own_aspect: std::cell::Cell<f64>,
    /// One tile on the stage (a share, a tile clicked, the speaker view's), and the strip of the others beside it or
    /// below it.
    stage_box: gtk::Box,
    stage_main: gtk::Box,
    strip: gtk::Box,
    strip_scroller: gtk::ScrolledWindow,
    /// The grid's pages: the previous and next page, and which it is.
    pager: gtk::Box,
    page_label: gtk::Label,
    page_previous: gtk::Button,
    page_next: gtk::Button,
    pages: std::cell::Cell<usize>,
    /// Empty cells after a later page's tiles, so they keep the first page's size.
    grid_fillers: RefCell<Vec<gtk::FlowBoxChild>>,
    /// The tiles' keys in the order they came.
    order: RefCell<Vec<String>>,
    /// The layout: what the person chose and did (`vox_core::call_layout`), and the arrangement shown.
    layout: RefCell<LayoutState>,
    arranged: RefCell<Option<Arrangement>>,
    /// The video layer each of the others' tiles asked the media server for last.
    layers: RefCell<HashMap<String, call_layout::Layer>>,
    /// The clock of the speaking times.
    epoch: std::time::Instant,
    /// The header's switch between the grid and the speaker view.
    layout_switch: adw::ToggleGroup,
    /// Set while the switch is moved to follow the layout, so that is not taken for the person's choice.
    following_layout: std::cell::Cell<bool>,
    /// Shares shown in a window of their own, by tile.
    share_windows: RefCell<HashMap<String, Rc<crate::share_window::ShareWindow>>>,
    /// The account, for where the conversation's layout is kept.
    account_key: String,
    /// Reactions floating up over the stage, and their animations while they run.
    reactions_layer: gtk::Fixed,
    floating: RefCell<Vec<adw::TimedAnimation>>,
    reactions_sent: std::cell::Cell<u32>,
    /// The window's content, whose header hides in full screen.
    view: adw::ToolbarView,
    status: gtk::Label,
    call: RefCell<Option<Arc<Call>>>,
    /// The call's own Nextcloud session, to tell the server this client left.
    client: RefCell<Option<vox_core::talk_api::Client>>,
    /// Which of this client's calls this window is (`vox_core::calls`): what it reports names it.
    generation: Generation,
    tiles: RefCell<HashMap<String, Tile>>,
    own_tile: Tile,
    running: Arc<AtomicBool>,
    /// On hold (call waiting's Hold & Answer): the microphone, the speakers and the camera let go, the call muted
    /// for the others ([`Call::set_held`]), the window hidden while another call is current.
    held: Arc<AtomicBool>,
    /// The line for the call on hold: "On hold: …" with Resume in the current call's window, or "On Hold" in the held
    /// call's own.
    hold_banner: adw::Banner,
    /// The conversation's name, for the other window's "On hold: …".
    name: String,
    /// Torn down: media stopped, the call handed over to be left.
    open: std::cell::Cell<bool>,
    /// The window is closed or closing.
    closed: std::cell::Cell<bool>,
    last_frame: RefCell<HashMap<String, std::time::Instant>>,
    /// The screen being shared, and whether its frames still flow.
    screen: RefCell<Option<(vox_linux::media::ScreenShare, Arc<AtomicBool>)>>,
    title: adw::WindowTitle,
    camera_on: Arc<AtomicBool>,
    mute_button: gtk::ToggleButton,
    /// The camera's button, turned off and made unavailable when there is no camera.
    camera_button: RefCell<Option<gtk::ToggleButton>>,
    /// When the first connection came up: the call's length counts from there.
    connected_at: std::cell::Cell<Option<std::time::Instant>>,
    /// While the HPB connection is taken up again: the subtitle says so rather than the call's length.
    reconnecting: std::cell::Cell<bool>,
    /// The main window and the call's conversation, to follow a move to another call (breakout rooms).
    parent: std::rc::Weak<Window>,
    token: String,
    /// The account's own Nextcloud session, for participants' names and pictures.
    session_client: vox_core::talk_api::Client,
    /// Participants' display names from the conversation's participants: by `s:` session id and `u:` user id.
    names: RefCell<HashMap<String, String>>,
    /// When the names were last asked for.
    names_asked: std::cell::Cell<Option<std::time::Instant>>,
    /// Whether the account may end the call for everyone (`vox_core::calls::can_end_for_everyone`).
    moderator: bool,
    /// Devices changed during the call, to the media thread; the camera's choice and how often it changed.
    audio_switch: RefCell<Option<std::sync::mpsc::Sender<AudioSwitch>>>,
    camera_device: Arc<Mutex<Option<String>>>,
    camera_changes: Arc<AtomicU64>,
    /// The device menus beside the microphone's and the camera's buttons.
    microphone_menu: gio::Menu,
    camera_menu: gio::Menu,
    /// The window's actions: the devices, and ending the call for everyone.
    actions: gio::SimpleActionGroup,
    hand_button: gtk::ToggleButton,
    /// The header's recording indicator, a red dot and its words in a pill, shown while the call is recorded.
    recording: gtk::Box,
    recording_icon: gtk::Image,
    recording_text: gtk::Label,
    /// The last line of live transcription, when it is on.
    caption: gtk::Label,
    transcription_button: gtk::ToggleButton,
    /// This client's session in the call, to name its own lines of transcription.
    own_session: RefCell<String>,
    /// How pictures are drawn here (`video`).
    video: crate::video::VideoDisplay,
    /// Lines already logged in this call, so each video path is logged once.
    logged: RefCell<std::collections::HashSet<String>>,
    /// The sheet before joining, while it is open.
    prejoin: RefCell<Option<Rc<crate::prejoin::Prejoin>>>,
    /// Toasts over the stage: "You are muted".
    toasts: adw::ToastOverlay,
    muted_notice: RefCell<MutedNotice>,
    muted_toast: RefCell<Option<adw::Toast>>,
    /// Set while the window takes the toast away itself, so that is not taken for the person's dismissing it.
    hiding_toast: std::cell::Cell<bool>,
    /// The raised hands in the order raised: the others' by session, one's own as [`OWN`].
    hands: RefCell<RaisedHands>,
    /// "Alice raised a hand" (`HandToast`), and the toast saying it while it shows.
    hand_toast: RefCell<HandToast>,
    hand_toast_shown: RefCell<Option<adw::Toast>>,
    push_to_talk: RefCell<PushToTalk>,
    /// While sharing, in the full view: what is shared, and Stop beside the controls.
    sharing_label: gtk::Label,
    stop_sharing: gtk::Button,
    share_button: RefCell<Option<gtk::ToggleButton>>,
    /// What is shared, in the core's words, while this client shares.
    shared: RefCell<Option<String>>,
    view_button: gtk::MenuButton,
    /// The Compact View: its widgets, whether it shows and whether sharing brought it (the share's end then takes it
    /// away), the size to go back to, the full view's lower part it hides, and its header button.
    compact: Rc<crate::compact::CompactView>,
    compact_on: std::cell::Cell<bool>,
    compact_by_sharing: std::cell::Cell<bool>,
    saved_size: std::cell::Cell<Option<SavedSize>>,
    lower: gtk::Box,
    compact_button: gtk::Button,
    /// The call's recording as the header shows it, for the Compact View's badge and what a screen reader hears.
    recording_state: std::cell::Cell<Recording>,
    /// The call's conversation's unread messages, for the Compact View's badge.
    unread: std::cell::Cell<u32>,
    /// How the call ended, once it did, for the Compact View's line.
    ending: RefCell<Option<Ending>>,
    /// What a screen reader last heard of the Compact View (`mini_call::announcement`).
    heard: RefCell<Heard>,
    /// The global mute key, bound while the call runs.
    mute_shortcut: RefCell<Option<vox_linux::shortcuts::MuteShortcut>>,
    /// The controls over video (`call_basics::controls_hide`; DESIGN.md, "The call window"): while someone's video
    /// shows in the full view, the controls float over the stage's foot in a pill, which hides a while after the
    /// pointer last moved. Whether it is over video now, its timer, whether the focus is in it, whether the keyboard
    /// was used since the last click (GTK's own focus ring fades after a while, so it cannot tell), its menus, and the
    /// corner tile's distance from the stage's foot (lifted over the pill while it covers the tile).
    controls_over: std::cell::Cell<bool>,
    controls_timer: RefCell<Option<glib::SourceId>>,
    controls_focus: std::cell::Cell<bool>,
    keyboard_used: std::cell::Cell<bool>,
    controls_menus: RefCell<Vec<gtk::MenuButton>>,
    corner_bottom: std::cell::Cell<i32>,
    /// The row of controls, and over video the floating pill that holds the lower part instead of the view's bottom
    /// bar, with whether the pointer rests on it (which holds it up).
    controls_row: gtk::Box,
    controls_float: gtk::Revealer,
    pointer_on_controls: std::cell::Cell<bool>,
    /// This window, for timers started where only a reference is at hand (the layout's `arrange`).
    me: RefCell<std::rc::Weak<CallWindow>>,
    /// The chat panel (DESIGN.md, "The call window"): the call's conversation at the window's end, its view made the
    /// first time it opens (a view of the same driver as the main window's), the Chat button at the controls' end with
    /// the unread count while the panel is hidden, whether it was open as the Compact View closed it, and whether
    /// this window told the account's driver that the conversation shows beside the call. `focus_in_chat_before`:
    /// whether the focus was in the panel before its last move, as libadwaita moves it out of a closing panel before
    /// saying the panel closed.
    split: adw::OverlaySplitView,
    chat: RefCell<Option<Rc<crate::conversation::ConversationView>>>,
    chat_button: gtk::ToggleButton,
    chat_badge: gtk::Label,
    chat_before_compact: std::cell::Cell<bool>,
    beside_told: std::cell::Cell<bool>,
    focus_in_chat_now: std::cell::Cell<bool>,
    focus_in_chat_before: std::cell::Cell<bool>,
}

/// The processing for a call, as the person chose it (both on by default): AEC3 (behind PipeWire's echo-cancel too,
/// ARCHITECTURE.md, "Audio"), then RNNoise. Read as the call starts: a change applies to the next call.
fn processing(settings: &vox_linux::store::Settings) -> Processing {
    let echo_cancellation = if settings.echo_cancellation { EchoCancellation::Aec3 } else { EchoCancellation::Off };
    Processing { echo_cancellation, noise_suppression: settings.noise_suppression_on() }
}

/// A participant's tile: their avatar, centred, and their video over it once it comes; their name, a muted
/// microphone, a raised hand and a pin in a pill at the foot, readable on any picture; its menu's button in the upper
/// right corner, shown while the pointer is over the tile.
fn tile(key: &str, name: &str, avatar_size: i32) -> Tile {
    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).visible(false).build();
    let avatar = adw::Avatar::new(avatar_size, Some(name), true);
    avatar.set_halign(gtk::Align::Center);
    avatar.set_valign(gtk::Align::Center);
    let label = gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).build();
    let muted = gtk::Image::builder().icon_name("vox-microphone-off-symbolic").visible(false).build();
    // Translators: the tooltip of a raised hand on a participant's tile in a call.
    let hand = gtk::Image::builder().icon_name("vox-raise-hand-symbolic").tooltip_text(tr("Hand raised")).visible(false).build();
    let hand_number = gtk::Label::builder().css_classes(["numeric", "call-hand-number"]).visible(false).build();
    // Translators: the tooltip of the pin on a tile one pinned to the stage of a call, for oneself alone.
    let pin = gtk::Image::builder().icon_name("vox-pin-symbolic").tooltip_text(tr("Pinned for you")).visible(false).build();
    let bar = gtk::Box::builder().spacing(6).halign(gtk::Align::Start).valign(gtk::Align::End).margin_start(NAME_MARGIN).margin_end(NAME_MARGIN).margin_bottom(NAME_MARGIN).css_classes(["osd", "call-tile-label"]).build();
    bar.append(&pin);
    bar.append(&muted);
    bar.append(&label);
    bar.append(&hand);
    bar.append(&hand_number);
    let overlay = gtk::Overlay::builder().child(&avatar).hexpand(true).vexpand(true).build();
    overlay.add_overlay(&picture);
    overlay.add_overlay(&bar);
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        // Translators: the button that opens the menu of a participant's tile in a call.
        .tooltip_text(tr("Tile Menu"))
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(6)
        .margin_end(6)
        .css_classes(["osd", "circular", "call-tile-menu"])
        .opacity(0.0)
        .build();
    overlay.add_overlay(&menu);
    let frame = gtk::Box::builder().css_classes(["call-tile"]).width_request(160).height_request(90).hexpand(true).vexpand(true).build();
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.append(&overlay);
    // The menu's button shows while the pointer is over the tile, or its menu is open.
    let hover = gtk::EventControllerMotion::new();
    hover.connect_enter(glib::clone!(#[weak] menu, move |_, _, _| menu.set_opacity(1.0)));
    hover.connect_leave(glib::clone!(#[weak] menu, move |_| if !menu.is_active() { menu.set_opacity(0.0) }));
    menu.connect_active_notify(glib::clone!(
        #[weak]
        hover,
        move |menu| {
            if !menu.is_active() && !hover.contains_pointer() {
                menu.set_opacity(0.0);
            }
        }
    ));
    frame.add_controller(hover);
    Tile {
        key: key.to_string(),
        frame,
        picture,
        avatar,
        name: label,
        label: bar,
        muted,
        hand,
        hand_number,
        pin,
        menu,
        speaking: std::cell::Cell::new(false),
        last_spoke: std::cell::Cell::new(None),
        user: RefCell::new(String::new()),
        camera_on: std::cell::Cell::new(true),
    }
}

/// The tooltips of the buttons that turn something on and off: what pressing does now, and its key.
fn toggle_tooltip(button: &gtk::ToggleButton, on: &str, off: &str) {
    button.set_tooltip_text(Some(if button.is_active() { on } else { off }));
}

/// A control and its menu as one: the button and a narrow arrow beside it, joined.
fn paired(button: &gtk::Widget, menu: &gtk::MenuButton, class: &str) -> gtk::Box {
    button.remove_css_class("circular");
    let pair = gtk::Box::builder().css_classes(["linked", class]).build();
    pair.append(button);
    pair.append(menu);
    pair
}

/// How far a tile's name sits from its foot, and from what covers the foot when it is lifted.
const NAME_MARGIN: i32 = 8;

/// How far the controls' pill over video floats from the stage's foot and sides.
const PILL_MARGIN: i32 = 16;

/// What the status line says when the camera did not start; it goes once the camera's pictures come.
const NO_CAMERA_FOUND: &str = to_translate("No camera found");
// Translators: in a call's window, when the system refuses the camera: GNOME's Settings, on its Apps page, allows it.
const CAMERA_NOT_ALLOWED: &str = to_translate("The camera is not allowed for Vox Nubis: Settings, Apps");
// Translators: in a call's window and before joining, when the camera sends its pictures in a format Vox Nubis cannot
// decode (another camera can be chosen beside the camera's button).
const CAMERA_FORMAT: &str = to_translate("The camera sends pictures in a format that cannot be read");
// Translators: in a call's window and before joining, when another app has the camera.
const CAMERA_BUSY: &str = to_translate("The camera is in use by another app");
// Translators: in a call's window and before joining, when the camera started and sent no picture.
const CAMERA_NO_PICTURE: &str = to_translate("The camera sends no picture: another app may be using it");
// Translators: in a call's window and before joining, when the camera stopped sending while in use.
const CAMERA_STOPPED: &str = to_translate("The camera stopped: it may have been unplugged");
// Translators: in a call's window and before joining, when the camera failed for another reason.
const CAMERA_FAILED: &str = to_translate("The camera could not start");
/// Every text [`camera_problem`] gives, which a picture from the camera takes away.
const CAMERA_PROBLEMS: [&str; 7] = [NO_CAMERA_FOUND, CAMERA_NOT_ALLOWED, CAMERA_FORMAT, CAMERA_BUSY, CAMERA_NO_PICTURE, CAMERA_STOPPED, CAMERA_FAILED];

/// What the person reads when the camera did not start or stopped: plain words on what to do (choose another camera,
/// close the other app, plug it in again); the GStreamer error goes to the log.
pub(crate) fn camera_problem(error: &vox_linux::media::MediaError) -> &'static str {
    use vox_linux::media::MediaError;
    tr(match error {
        MediaError::NoCamera => NO_CAMERA_FOUND,
        MediaError::CameraNotAllowed => CAMERA_NOT_ALLOWED,
        MediaError::CameraFormat(_) => CAMERA_FORMAT,
        MediaError::CameraBusy(_) => CAMERA_BUSY,
        MediaError::NoPicture(_) => CAMERA_NO_PICTURE,
        MediaError::Stopped(_) => CAMERA_STOPPED,
        MediaError::GStreamer(_) => CAMERA_FAILED,
    })
}

/// A problem the media thread tells the window: the microphone's or the speakers' (in its own words), or the camera's.
enum Problem {
    Audio(String),
    Camera(&'static str),
}

/// Whether joining the conversation's call asks the person to agree to being recorded first.
pub fn needs_consent(session: &Session, conversation: &Conversation) -> bool {
    vox_core::calls::needs_consent(&session.talk(), conversation)
}

/// Now, in milliseconds since the epoch: when one's own hand went up, as Talk's `raiseHand` tells it.
fn epoch_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
}

/// What the call window says when a call ended without this client leaving (`CallEvent::Ended`).
fn ended_label(reason: &str) -> String {
    if reason != "ended for everyone" && !reason.starts_with("signaling") {
        log::info!("the call ended: {}", vox_core::failure::redact(reason));
    }
    vox_core::calls::ended_words(reason).to_string()
}

impl CallWindow {
    /// Opens the call's window and joins, after the sheet before joining where `sheet` says
    /// (`vox_core::call_basics::shows_sheet`).
    pub fn start(parent: &Rc<Window>, generation: Generation, session: Session, conversation: Conversation, video: bool, sheet: bool) -> Rc<Self> {
        // Translators: the title of a call's window: {name} is the conversation's name.
        let window = adw::Window::builder().title(fill(tr("Call: {name}"), &[("name", &conversation.display_name)])).default_width(900).default_height(620).build();
        if let Some(app) = parent.window.application() {
            window.set_application(Some(&app));
        }
        let grid = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(1).max_children_per_line(1).row_spacing(8).column_spacing(8).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Fill).build();
        let status = gtk::Label::builder().label(tr("Joining…")).css_classes(["dim-label"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).margin_start(12).margin_end(12).build();
        // Translators: the name on one's own tile in a call: {name} is one's own name.
        let own_tile = tile(OWN, &fill(tr("{name} (you)"), &[("name", &session.account.display_name)]), 48);
        let settings = parent.store.settings();
        let account_key = session.account.key();
        let mut layout = LayoutState::new(parent.store.call_layout(&account_key, &conversation.token), StripPlacement::parse(&settings.call_strip));
        // Fewer tiles to a page of the grid, for a check of the pages with few people (WORKFLOWS.md, "Try it against the lab").
        layout.page_size = std::env::var("VOX_NUBIS_CALL_PAGE_SIZE").ok().and_then(|size| size.parse().ok()).unwrap_or(0);
        let chosen = |name: &str| (!name.is_empty()).then(|| name.to_string());
        let this = Rc::new(CallWindow {
            window,
            grid,
            stage: gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).vexpand(true).build(),
            waiting_avatar: adw::Avatar::new(128, Some(&conversation.display_name), true),
            corner: gtk::Box::builder().halign(gtk::Align::End).valign(gtk::Align::End).margin_end(20).margin_bottom(12).width_request(240).height_request(135).css_classes(["call-corner"]).build(),
            narrow: std::cell::Cell::new(false),
            stage_size: std::cell::Cell::new((0.0, 0.0)),
            strip_side: std::cell::Cell::new(None),
            stage_overlay: gtk::Overlay::builder().vexpand(true).build(),
            corner_height: std::cell::Cell::new(135),
            own_aspect: std::cell::Cell::new(16.0 / 9.0),
            stage_box: gtk::Box::builder().spacing(8).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).build(),
            stage_main: gtk::Box::builder().vexpand(true).hexpand(true).build(),
            strip: gtk::Box::builder().spacing(8).halign(gtk::Align::Center).valign(gtk::Align::Center).build(),
            strip_scroller: gtk::ScrolledWindow::new(),
            pager: gtk::Box::builder().spacing(6).halign(gtk::Align::Center).margin_top(8).visible(false).css_classes(["osd", "call-pager"]).build(),
            page_label: gtk::Label::builder().css_classes(["numeric"]).build(),
            // Translators: the buttons that move between pages of tiles in a call, with their keys.
            page_previous: gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(tr("Previous Page (Page Up)")).css_classes(["flat", "circular"]).build(),
            page_next: gtk::Button::builder().icon_name("go-next-symbolic").tooltip_text(tr("Next Page (Page Down)")).css_classes(["flat", "circular"]).build(),
            pages: std::cell::Cell::new(1),
            grid_fillers: RefCell::new(Vec::new()),
            order: RefCell::new(Vec::new()),
            layout: RefCell::new(layout),
            arranged: RefCell::new(None),
            layers: RefCell::new(HashMap::new()),
            epoch: std::time::Instant::now(),
            layout_switch: adw::ToggleGroup::builder().visible(false).css_classes(["flat"]).build(),
            following_layout: std::cell::Cell::new(false),
            share_windows: RefCell::new(HashMap::new()),
            account_key,
            reactions_layer: gtk::Fixed::builder().can_target(false).build(),
            floating: RefCell::new(Vec::new()),
            reactions_sent: std::cell::Cell::new(0),
            view: adw::ToolbarView::new(),
            status,
            call: RefCell::new(None),
            client: RefCell::new(None),
            generation,
            tiles: RefCell::new(HashMap::new()),
            own_tile,
            running: Arc::new(AtomicBool::new(true)),
            held: Arc::new(AtomicBool::new(false)),
            hold_banner: adw::Banner::builder().button_label(vox_core::calls::resume_label()).revealed(false).build(),
            name: conversation.display_name.clone(),
            open: std::cell::Cell::new(true),
            closed: std::cell::Cell::new(false),
            last_frame: RefCell::new(HashMap::new()),
            screen: RefCell::new(None),
            // Translators: the subtitle of a call's window while it joins.
            // With more than one account, whose call it is, after its name.
            title: adw::WindowTitle::new(&vox_core::accounts::titled(&conversation.display_name, &parent.label_of(&vox_core::store::AccountKey::of(&session.account)).text), tr("Joining")),
            camera_on: Arc::new(AtomicBool::new(video)),
            camera_button: RefCell::new(None),
            // Translators: the tooltips of a call's buttons, each with its key.
            mute_button: gtk::ToggleButton::builder().icon_name("audio-input-microphone-symbolic").tooltip_text(tr("Mute (M)")).css_classes(["circular"]).build(),
            connected_at: std::cell::Cell::new(None),
            reconnecting: std::cell::Cell::new(false),
            parent: Rc::downgrade(parent),
            token: conversation.token.clone(),
            session_client: session.client.clone(),
            names: RefCell::new(HashMap::new()),
            names_asked: std::cell::Cell::new(None),
            moderator: vox_core::calls::can_end_for_everyone(&conversation),
            audio_switch: RefCell::new(None),
            camera_device: Arc::new(Mutex::new(chosen(&settings.camera))),
            camera_changes: Arc::new(AtomicU64::new(0)),
            microphone_menu: gio::Menu::new(),
            camera_menu: gio::Menu::new(),
            actions: gio::SimpleActionGroup::new(),
            hand_button: gtk::ToggleButton::builder().icon_name("vox-raise-hand-symbolic").css_classes(["circular"]).build(),
            recording: gtk::Box::builder().spacing(6).valign(gtk::Align::Center).margin_start(6).css_classes(["recording-indicator"]).visible(false).build(),
            recording_icon: gtk::Image::from_icon_name("media-record-symbolic"),
            recording_text: gtk::Label::new(Some(tr("Recording"))),
            caption: gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).margin_start(12).margin_end(12).visible(false).build(),
            // Translators: a call's button that shows the server's live captions of what is said.
            transcription_button: gtk::ToggleButton::builder().icon_name("media-view-subtitles-symbolic").tooltip_text(tr("Live Transcription")).css_classes(["circular"]).build(),
            own_session: RefCell::new(String::new()),
            video: crate::video::VideoDisplay::new(&gtk::prelude::WidgetExt::display(&parent.window)),
            logged: RefCell::new(std::collections::HashSet::new()),
            prejoin: RefCell::new(None),
            toasts: adw::ToastOverlay::new(),
            muted_notice: RefCell::new(MutedNotice::default()),
            muted_toast: RefCell::new(None),
            hiding_toast: std::cell::Cell::new(false),
            hands: RefCell::new(RaisedHands::default()),
            hand_toast: RefCell::new(HandToast::new(epoch_ms())),
            hand_toast_shown: RefCell::new(None),
            push_to_talk: RefCell::new(PushToTalk::default()),
            sharing_label: gtk::Label::builder().css_classes(["heading"]).ellipsize(gtk::pango::EllipsizeMode::End).margin_top(6).visible(false).build(),
            // Translators: the button that stops sharing one's screen in a call.
            stop_sharing: gtk::Button::builder().label(tr("Stop")).tooltip_text(tr("Stop Sharing")).css_classes(["pill", "destructive-action"]).visible(false).build(),
            share_button: RefCell::new(None),
            shared: RefCell::new(None),
            // Translators: the button of a call's menu of how it is laid out.
            view_button: gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text(tr("View")).build(),
            compact: crate::compact::CompactView::new(),
            compact_on: std::cell::Cell::new(false),
            compact_by_sharing: std::cell::Cell::new(false),
            saved_size: std::cell::Cell::new(None),
            lower: gtk::Box::new(gtk::Orientation::Vertical, 0),
            // Translators: the header button that makes a call's window small, with one tile, to keep it in view.
            compact_button: gtk::Button::builder().icon_name("view-restore-symbolic").tooltip_text(tr("Compact View")).build(),
            recording_state: std::cell::Cell::new(Recording::Off),
            unread: std::cell::Cell::new(0),
            ending: RefCell::new(None),
            heard: RefCell::new(Heard::default()),
            mute_shortcut: RefCell::new(None),
            controls_over: std::cell::Cell::new(false),
            controls_timer: RefCell::new(None),
            controls_focus: std::cell::Cell::new(false),
            keyboard_used: std::cell::Cell::new(false),
            controls_menus: RefCell::new(Vec::new()),
            corner_bottom: std::cell::Cell::new(CORNER_MARGIN_Y as i32),
            controls_row: gtk::Box::builder().spacing(12).halign(gtk::Align::Center).margin_top(12).margin_bottom(12).build(),
            controls_float: gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::Crossfade)
                .transition_duration(200)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::End)
                .margin_start(PILL_MARGIN)
                .margin_end(PILL_MARGIN)
                .margin_bottom(PILL_MARGIN)
                .build(),
            pointer_on_controls: std::cell::Cell::new(false),
            me: RefCell::new(std::rc::Weak::new()),
            // At the window's end, a third of it (320 to 420 points), narrowing the stage; over the stage below 880
            // points (`build`'s breakpoints). Opened by its button or F9, not by a swipe that would fight a tile's drag.
            split: adw::OverlaySplitView::builder()
                .sidebar_position(gtk::PackType::End)
                .min_sidebar_width(320.0)
                .max_sidebar_width(420.0)
                .sidebar_width_fraction(0.34)
                .show_sidebar(false)
                .enable_show_gesture(false)
                .build(),
            chat: RefCell::new(None),
            chat_button: gtk::ToggleButton::builder().icon_name("vox-chat-symbolic").css_classes(["circular"]).build(),
            chat_badge: gtk::Label::builder().css_classes(["unread-badge", "alerting", "call-chat-badge", "numeric"]).halign(gtk::Align::End).valign(gtk::Align::Start).visible(false).can_target(false).accessible_role(gtk::AccessibleRole::Presentation).build(),
            chat_before_compact: std::cell::Cell::new(false),
            beside_told: std::cell::Cell::new(false),
            focus_in_chat_now: std::cell::Cell::new(false),
            focus_in_chat_before: std::cell::Cell::new(false),
        });
        *this.me.borrow_mut() = Rc::downgrade(&this);
        let talk = session.talk();
        // The reactions the server takes in a call, else Talk's own list.
        let reactions = call_basics::reactions(&talk.config);
        this.build(video, call_basics::live_transcription(&talk.config), &reactions);
        this.wire_tile(&this.own_tile);
        parent.load_conversation_avatar(&conversation, &this.waiting_avatar);
        this.load_avatar(&this.own_tile, &session.account.user_id);
        this.arrange();
        this.window.present();
        let consent = needs_consent(&session, &conversation);
        if sheet {
            this.title.set_subtitle(tr("Not Joined Yet"));
            this.status.set_label("");
            let name = conversation.display_name.clone();
            let prejoin = crate::prejoin::Prejoin::show(&this.window, &parent.store, &name, &this.own_tile.avatar, video, consent, glib::clone!(
                #[weak]
                this,
                #[weak]
                parent,
                move |choices| {
                    this.prejoin.borrow_mut().take();
                    let Some(choices) = choices.filter(|_| parent.call_ready(this.generation)) else {
                        this.close_window();
                        return;
                    };
                    // What was chosen holds in the call: muted, the camera on or off (the devices are the settings).
                    if let Ok(mut camera) = this.camera_device.lock() {
                        *camera = choices.camera_device.clone();
                    }
                    // The menus beside the buttons show the devices chosen in the sheet, not those set when the
                    // window opened.
                    for (action, device) in [("microphone", &choices.microphone), ("speakers", &choices.speakers), ("camera", &choices.camera_device)] {
                        this.action(action).set_state(&device.clone().unwrap_or_default().to_variant());
                    }
                    this.mute_button.set_active(choices.muted);
                    if let Some(camera) = this.camera_button.borrow().as_ref() {
                        camera.set_active(choices.camera);
                    }
                    this.join(&parent, session.clone(), &conversation, video, consent);
                }
            ));
            *this.prejoin.borrow_mut() = Some(prejoin);
        } else {
            this.join(parent, session, &conversation, video, consent);
        }
        this
    }

    /// Joins the call, with `recording_consent` where the person agreed to being recorded.
    fn join(self: &Rc<Self>, parent: &Rc<Window>, session: Session, conversation: &Conversation, video: bool, recording_consent: bool) {
        let this = self.clone();
        this.status.set_label(tr("Joining…"));
        let settings = parent.store.settings();
        // The camera can be turned on in a call started as audio: the call sends video whenever the camera is on, and
        // starts with it off (its capture runs only while it is on).
        let mut options = CallOptions {
            audio: true,
            video: true,
            nick: session.account.display_name.clone(),
            silent: false,
            processing: processing(&settings),
            recording_consent,
            ..Default::default()
        };
        let decoder_plan = this.video.decoder_plan();
        // The call's account, which a certificate refused is asked about and trusted for.
        let asked_session = session.clone();
        // A Nextcloud session of the call's own (talk-api, `Client::fresh_session`); a clone shares it, to leave with.
        let client = session.client.fresh_session();
        let leave_client = client.clone();
        let token = conversation.token.clone();
        let generation = this.generation;
        let (events_tx, events_rx) = async_channel::unbounded::<CallEvent>();
        tasks::run(async move {
            // The probe may still be running: waited for off the window's thread.
            let factories = tokio::task::spawn_blocking(move || (decoder_plan.factory(), vox_linux::encoder::encoder_factory(vox_linux::probe::probe()))).await.ok();
            if let Some((decoders, encoders)) = factories {
                options.video_decoder = Some(decoders);
                options.video_encoders = Some(encoders);
            }
            options.codecs = vox_call::codecs::codecs_from_env();
            if let Ok(mut lines) = CALL_VIDEO.lock() {
                lines.clear();
            }
            // A certificate refused (the HPB's, on another host) comes back to be asked about.
            let refused = |error: vox_call::call::CallError| {
                let certificate = match &error {
                    vox_call::call::CallError::Api(api) => api.untrusted_certificate().cloned(),
                    _ => None,
                };
                // In words (`vox_core::failure`); the technical reason goes to the log.
                let words = match &error {
                    vox_call::call::CallError::Api(api) => vox_core::failure::say(vox_core::failure::Action::JoinCall, api),
                    other => {
                        log::warn!("joining the call failed: {}", vox_core::failure::redact(&other.to_string()));
                        format!("{}.", vox_core::failure::Action::JoinCall.failed())
                    }
                };
                (words, certificate)
            };
            let (call, mut events) = Call::start(client, &token, options, &IntentTicket::person()).await.map_err(refused)?;
            if !video {
                call.set_camera(false);
            }
            tasks::runtime().spawn(async move {
                while let Some(event) = events.recv().await {
                    if events_tx.send(event).await.is_err() {
                        break;
                    }
                }
            });
            Ok::<_, (String, Option<vox_core::talk_api::PresentedCertificate>)>(Arc::new(call))
        }, glib::clone!(
            #[weak]
            parent,
            #[strong]
            this,
            move |result| match result {
                Ok(call) => {
                    // Hung up, or replaced, while joining: the main window leaves the call that arrived.
                    if !parent.call_joined(generation, &this.token, call.clone(), leave_client.clone()) {
                        return;
                    }
                    *this.call.borrow_mut() = Some(call.clone());
                    *this.client.borrow_mut() = Some(leave_client);
                    // What the person set while joining holds: muted stays muted, a camera turned off stays off, a
                    // raised hand stays up.
                    if this.mute_button.is_active() {
                        call.set_muted(true);
                    }
                    if this.hand_button.is_active() {
                        call.raise_hand(true);
                    }
                    if video && !this.camera_on.load(Ordering::Relaxed) {
                        call.set_camera(false);
                    } else if !video && this.camera_on.load(Ordering::Relaxed) {
                        call.set_camera(true);
                    }
                    this.action("end-for-everyone").set_enabled(true);
                    this.start_media(call, &parent);
                }
                Err((error, certificate)) => {
                    if this.open.get() {
                        this.status.set_label(&error);
                        this.title.set_subtitle(tr("Could not join"));
                    }
                    parent.call_failed(generation);
                    // The High Performance Backend on another host, with a certificate the system does not trust:
                    // asked about, and once trusted the call is joined again.
                    if let Some(certificate) = certificate {
                        let token = this.token.clone();
                        // Translators: what a server is used for, in the dialog about its untrusted certificate:
                        // Nextcloud's signaling server for calls, by its name.
                        crate::certificates::refused_elsewhere(&parent, asked_session.clone(), &certificate, tr("The High Performance Backend (calls)"), Some(this.window.upcast_ref()), move |window| {
                            window.join_call(&token, video, call_basics::Entry::Move);
                        });
                    }
                }
            }
        ));
        // Looked up per event, so the loop does not keep a closed window alive.
        let weak = Rc::downgrade(&this);
        glib::spawn_future_local(async move {
            while let Ok(event) = events_rx.recv().await {
                let Some(this) = weak.upgrade() else { break };
                this.on_event(event);
            }
        });
    }

    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// The account the call is on.
    pub fn account(&self) -> vox_core::store::AccountKey {
        vox_core::store::AccountKey::from_kept(self.account_key.as_str())
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// The window itself, while it is the one in front (Go To shows over it then).
    pub fn active_window(&self) -> Option<adw::Window> {
        self.window.is_active().then(|| self.window.clone())
    }

    /// Closes the window (once), which hangs the call up.
    pub fn close_window(&self) {
        if !self.closed.replace(true) {
            self.window.close();
        }
    }

    /// Whether the camera is on, so a moved call keeps it.
    /// The call as Go To's commands see it.
    pub fn palette_context(&self) -> vox_core::palette::commands::CallContext {
        let share = self.share_button.borrow().as_ref().is_some_and(|share| share.is_sensitive() && share.is_visible());
        vox_core::palette::commands::CallContext {
            muted: self.mute_button.is_active(),
            camera_on: self.camera_button.borrow().as_ref().is_some_and(gtk::prelude::ToggleButtonExt::is_active),
            hand_raised: self.hand_button.is_active(),
            can_share_screen: share,
            speaker_view: self.layout.borrow().choice == vox_core::call_layout::LayoutChoice::Speaker,
            moderator: self.actions.lookup_action("end-for-everyone").is_some_and(|action| action.is_enabled()),
            chat_shown: self.chat_shown(),
        }
    }

    /// Runs one of Go To's call commands, as the call window's own button or key does.
    pub fn run_palette_command(self: &Rc<Self>, name: &str) {
        let toggle = |button: &gtk::ToggleButton| button.set_active(!button.is_active());
        match name {
            "mute" | "unmute" => toggle(&self.mute_button),
            "camera-on" | "camera-off" => {
                if let Some(camera) = self.camera_button.borrow().as_ref() {
                    toggle(camera);
                }
            }
            "raise-hand" | "lower-hand" => toggle(&self.hand_button),
            "share-screen" => {
                self.present();
                if let Some(share) = self.share_button.borrow().as_ref() {
                    share.set_active(true);
                }
            }
            "grid-view" => {
                self.choose_layout(vox_core::call_layout::LayoutChoice::Grid);
                self.show_choice();
            }
            "speaker-view" => {
                self.choose_layout(vox_core::call_layout::LayoutChoice::Speaker);
                self.show_choice();
            }
            "end-call-for-everyone" => {
                self.present();
                self.confirm_end_for_everyone();
            }
            "show-chat" | "hide-chat" => {
                self.present();
                self.toggle_chat();
            }
            _ => {}
        }
    }

    pub fn camera_on(&self) -> bool {
        self.camera_on.load(Ordering::Relaxed)
    }

    /// The conversation's session the call is in, once joined.
    pub fn session(&self) -> Option<String> {
        self.call.borrow().as_ref().map(|call| call.nextcloud_session())
    }

    /// The conversation's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Puts the call on hold, or takes it off (call waiting): held, the others see this client muted with its camera
    /// off and receive nothing of it, nothing of theirs is played or decoded (`Call::set_held`), the microphone, the
    /// speakers and the camera are let go (their lights go out), sharing the screen stops, and the window hides. Taken
    /// off hold, the microphone and the camera come back as the person had them (the buttons kept their state).
    pub fn set_held(&self, held: bool) {
        if self.held.swap(held, Ordering::Relaxed) == held {
            return;
        }
        if let Some(call) = self.call.borrow().as_ref() {
            call.set_held(held);
        }
        if held {
            self.stop_screen_share();
            self.window.set_visible(false);
        }
        log::info!("call: {}", if held { "on hold" } else { "resumed" });
    }

    /// The line for the call on hold (`vox_core::calls::on_hold_line`), with Resume; none hides it.
    pub fn show_hold_line(&self, line: Option<String>) {
        match line {
            Some(line) => {
                self.hold_banner.set_title(&line);
                self.hold_banner.set_revealed(true);
            }
            None => self.hold_banner.set_revealed(false),
        }
    }

    /// Hanging up, here: the media stops at once, and the call with its session is handed over to be left (the
    /// main window tells the server). Only the first time; `None` when joining has not brought a call yet.
    pub fn tear_down(&self) -> Option<(Arc<Call>, vox_core::talk_api::Client)> {
        if !self.open.replace(false) {
            return None;
        }
        self.running.store(false, Ordering::Relaxed);
        self.mute_shortcut.borrow_mut().take();
        self.stop_screen_share();
        let call = self.call.borrow_mut().take()?;
        let client = self.client.borrow_mut().take()?;
        Some((call, client))
    }

    fn build(self: &Rc<Self>, video: bool, live_transcription: bool, supported_reactions: &[String]) {
        let mute = self.mute_button.clone();
        mute.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                let muted = button.is_active();
                button.set_icon_name(if muted { "vox-microphone-off-symbolic" } else { "audio-input-microphone-symbolic" });
                toggle_tooltip(button, tr("Unmute (M)"), tr("Mute (M)"));
                this.own_tile.muted.set_visible(muted);
                if let Some(call) = this.call.borrow().as_ref() {
                    call.set_muted(muted);
                }
                let change = this.muted_notice.borrow_mut().muted(muted, this.now_ms());
                this.show_muted_notice(change);
                this.show_compact_state();
                if let Some(parent) = this.parent.upgrade() {
                    parent.update_tray();
                }
            }
        ));
        let camera = gtk::ToggleButton::builder().icon_name(if video { "camera-video-symbolic" } else { "vox-camera-off-symbolic" }).active(video).css_classes(["circular"]).build();
        toggle_tooltip(&camera, tr("Turn Camera Off (V)"), tr("Turn Camera On (V)"));
        camera.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                let on = button.is_active();
                button.set_icon_name(if on { "camera-video-symbolic" } else { "vox-camera-off-symbolic" });
                toggle_tooltip(button, tr("Turn Camera Off (V)"), tr("Turn Camera On (V)"));
                this.camera_on.store(on, Ordering::Relaxed);
                // One's own tile shows the avatar while the camera is off, and until its first picture once on.
                this.own_tile.picture.set_visible(false);
                if !on {
                    this.own_tile.avatar.set_visible(true);
                }
                if let Some(call) = this.call.borrow().as_ref() {
                    call.set_camera(on);
                }
            }
        ));
        *self.camera_button.borrow_mut() = Some(camera.clone());
        let hand = self.hand_button.clone();
        hand.set_tooltip_text(Some(tr("Raise Hand (R)")));
        hand.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                toggle_tooltip(button, tr("Lower Hand (R)"), tr("Raise Hand (R)"));
                if let Some(call) = this.call.borrow().as_ref() {
                    call.raise_hand(button.is_active());
                }
                if this.hands.borrow_mut().set(OWN, button.is_active(), None, epoch_ms()) {
                    this.show_hands(true);
                }
            }
        ));
        let share = gtk::ToggleButton::builder().icon_name("vox-display-symbolic").tooltip_text(tr("Share Screen")).css_classes(["circular"]).build();
        *self.share_button.borrow_mut() = Some(share.clone());
        // While sharing, the small window's Stop.
        self.stop_sharing.connect_clicked(glib::clone!(
            #[weak]
            share,
            move |_| share.set_active(false)
        ));
        share.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                if button.is_active() {
                    this.start_screen_share(button);
                } else {
                    this.stop_screen_share();
                }
            }
        ));
        // Six to a line, as Talk's own picker has them; a reaction sent floats up as received ones do.
        let reactions = gtk::Grid::builder().row_spacing(2).column_spacing(2).build();
        for (index, emoji) in supported_reactions.iter().enumerate() {
            let button = gtk::Button::builder().label(emoji).tooltip_text(emoji).css_classes(["flat", "call-reaction-pick"]).build();
            let emoji = emoji.clone();
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    if let Some(call) = this.call.borrow().as_ref() {
                        call.send_reaction(&emoji);
                        // Translators: oneself, beside an emoji one sent as a reaction in a call.
                        this.float_reaction(&emoji, tr("You"));
                    }
                }
            ));
            reactions.attach(&button, (index % 6) as i32, (index / 6) as i32, 1, 1);
        }
        // Translators: the button that sends an emoji as a reaction in a call.
        let react = gtk::MenuButton::builder().icon_name("face-smile-symbolic").tooltip_text(tr("React")).popover(&gtk::Popover::builder().child(&reactions).build()).css_classes(["circular"]).build();
        let transcription = self.transcription_button.clone();
        transcription.set_visible(live_transcription);
        transcription.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                if let Some(call) = this.call.borrow().as_ref() {
                    call.set_live_transcription(button.is_active());
                }
                if !button.is_active() {
                    this.caption.set_visible(false);
                }
            }
        ));
        let leave = gtk::Button::builder().icon_name("call-stop-symbolic").tooltip_text(tr("Leave Call")).css_classes(["circular", "call-hang-up"]).build();
        leave.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.close_window()
        ));
        self.add_actions();
        let devices_button = |menu: &gio::Menu, tooltip: &str| {
            let button = gtk::MenuButton::builder().icon_name("pan-up-symbolic").menu_model(menu).tooltip_text(tooltip).direction(gtk::ArrowType::Up).build();
            // The lists are read again each time a menu opens: a headset plugged in mid-call is offered.
            button.connect_active_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |button| {
                    if button.is_active() {
                        this.list_devices();
                    }
                }
            ));
            button
        };
        // Translators: the tooltip of the button beside Mute that chooses the microphone and the speakers.
        let microphone_pair = paired(mute.upcast_ref(), &devices_button(&self.microphone_menu, tr("Microphone and Speakers")), "call-control-pair");
        let camera_pair = paired(camera.upcast_ref(), &devices_button(&self.camera_menu, tr("Camera")), "call-control-pair");
        // Ending for everyone is a moderator's, kept apart from Leave in its own menu, and asked about first.
        let leave_control: gtk::Widget = if self.moderator {
            let menu = gio::Menu::new();
            // Translators: in the menu beside Leave Call, for moderators.
            menu.append(Some(tr("End Call for Everyone…")), Some("call.end-for-everyone"));
            let more = gtk::MenuButton::builder().icon_name("pan-up-symbolic").menu_model(&menu).tooltip_text(tr("More Ways to Leave")).direction(gtk::ArrowType::Up).css_classes(["call-hang-up"]).build();
            paired(leave.upcast_ref(), &more, "call-hang-up-pair").upcast()
        } else {
            leave.clone().upcast()
        };
        self.list_devices();
        // The chat panel's button, with the conversation's unread count on it while the panel is hidden.
        let chat = gtk::Overlay::builder().child(&self.chat_button).build();
        chat.add_overlay(&self.chat_badge);
        self.show_chat_state();
        let controls = self.controls_row.clone();
        for control in [microphone_pair.upcast_ref::<gtk::Widget>(), camera_pair.upcast_ref(), share.upcast_ref(), self.stop_sharing.upcast_ref(), hand.upcast_ref(), react.upcast_ref(), transcription.upcast_ref(), chat.upcast_ref(), &leave_control] {
            control.set_height_request(48);
            controls.append(control);
        }
        self.wire_compact(&camera, &share);
        for single in [mute.upcast_ref::<gtk::Widget>(), camera.upcast_ref(), share.upcast_ref(), hand.upcast_ref(), react.upcast_ref(), transcription.upcast_ref(), self.chat_button.upcast_ref(), leave.upcast_ref()] {
            single.set_size_request(48, 48);
        }
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let scrolled = gtk::ScrolledWindow::builder().child(&self.grid).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        // The grid's pages: a pill at its foot, while there is more than one.
        self.pager.append(&self.page_previous);
        self.pager.append(&self.page_label);
        self.pager.append(&self.page_next);
        for (button, forward) in [(&self.page_previous, false), (&self.page_next, true)] {
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.turn_page(forward)
            ));
        }
        // The pager sits under the grid, so it covers no tile's name.
        scrolled.set_vexpand(true);
        let grid_view = gtk::Box::new(gtk::Orientation::Vertical, 0);
        grid_view.append(&scrolled);
        grid_view.append(&self.pager);
        // One on the stage, the others in a strip beside it or under it, that scrolls when they do not fit.
        self.stage_main.set_overflow(gtk::Overflow::Hidden);
        self.strip_scroller.set_child(Some(&self.strip));
        self.stage_box.append(&self.stage_main);
        self.stage_box.append(&self.strip_scroller);
        // Everyone shown hidden (without video, and one's own).
        let hidden = adw::StatusPage::builder().icon_name("vox-camera-off-symbolic").title(tr("Nobody Shown")).description(tr("Participants without video are hidden")).build();
        // Nobody else in the call yet: the conversation's picture and name, rather than one's own tile filling it.
        let waiting = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Center).halign(gtk::Align::Center).build();
        waiting.append(&self.waiting_avatar);
        waiting.append(&gtk::Label::builder().label(self.title.title()).css_classes(["title-2"]).wrap(true).justify(gtk::Justification::Center).build());
        waiting.append(&gtk::Label::builder().label(tr("Waiting for others to join")).css_classes(["dim-label"]).build());
        self.stage.add_named(&waiting, Some("waiting"));
        self.stage.add_named(&grid_view, Some("grid"));
        self.stage.add_named(&self.stage_box, Some("stage"));
        self.stage.add_named(&hidden, Some("hidden"));
        self.stage.set_visible_child_name("waiting");
        let stage = self.stage_overlay.clone();
        stage.set_child(Some(&self.stage));
        stage.add_overlay(&self.corner);
        // Reactions float over everything, and let every click through.
        stage.add_overlay(&self.reactions_layer);
        stage.set_measure_overlay(&self.reactions_layer, false);
        // The stage's size, for where the strip goes: a drawing area over it that draws nothing and tells its size.
        let watcher = gtk::DrawingArea::builder().can_target(false).build();
        watcher.connect_resize(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, width, height| this.stage_resized(f64::from(width), f64::from(height))
        ));
        stage.add_overlay(&watcher);
        stage.set_measure_overlay(&watcher, false);
        // Over video the controls float over the stage's foot in a dark pill (`follow_video`), under the toasts.
        stage.add_overlay(&self.controls_float);
        stage.set_measure_overlay(&self.controls_float, false);
        // "You are muted" sits over the stage's foot, above the controls: the toasts are an overlay of their own, as
        // small as the toast showing, so they can be lifted over the controls' bar while it covers the stage's foot
        // (`lift_over_controls`) and take no click elsewhere.
        self.toasts.set_child(Some(&gtk::Box::builder().can_target(false).build()));
        self.toasts.set_halign(gtk::Align::Center);
        self.toasts.set_valign(gtk::Align::End);
        stage.add_overlay(&self.toasts);
        stage.set_measure_overlay(&self.toasts, false);
        self.own_tile.frame.add_css_class("call-corner-tile");
        self.corner.append(&self.own_tile.frame);
        self.drag_corner();
        column.append(&stage);
        // What the Compact View hides: the caption, the status line, what is shared and the controls. The view's
        // bottom bar, under the stage; over video it moves into the floating pill (`follow_video`).
        self.lower.append(&self.caption);
        self.lower.append(&self.status);
        self.lower.append(&self.sharing_label);
        self.lower.append(&controls);
        self.wire_controls_over(&controls);
        let view = self.view.clone();
        view.add_bottom_bar(&self.lower);
        let header = adw::HeaderBar::builder().title_widget(&self.title).build();
        self.recording.append(&self.recording_icon);
        self.recording.append(&self.recording_text);
        header.pack_start(&self.recording);
        // The view's menu: where the strip goes, and what is hidden.
        let view_menu = gio::Menu::new();
        let strip = gio::Menu::new();
        // Translators: where the row of participants' tiles goes while a shared screen fills the call.
        for (label, placement) in [(tr("Automatic"), StripPlacement::Auto), (tr("At the Side"), StripPlacement::Side), (tr("Below"), StripPlacement::Below)] {
            strip.append_item(&crate::menus::item(label, "call.strip", Some(&placement.key().to_variant())));
        }
        view_menu.append_section(Some(tr("People Strip")), &strip);
        let hide = gio::Menu::new();
        hide.append(Some(tr("Hide Participants Without Video")), Some("call.hide-without-video"));
        hide.append(Some(tr("Hide My Video")), Some("call.hide-own"));
        view_menu.append_section(None, &hide);
        self.view_button.set_menu_model(Some(&view_menu));
        header.pack_end(&self.view_button);
        header.pack_end(&self.compact_button);
        self.compact_button.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.enter_compact(false)
        ));
        // The grid or the speaker view, while more than one other is in the call: the choice holds, and is kept for
        // the conversation's next call.
        // Translators: a call's two layouts: every tile in a grid, or the one who speaks large; L switches.
        for (name, icon, tooltip) in [("grid", "view-grid-symbolic", tr("Grid (L)")), ("speaker", "vox-speaker-view-symbolic", tr("Speaker View (L)"))] {
            self.layout_switch.add(adw::Toggle::builder().name(name).icon_name(icon).tooltip(tooltip).build());
        }
        self.show_choice();
        self.layout_switch.connect_active_name_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |switch| {
                if this.following_layout.get() {
                    return;
                }
                let choice = switch.active_name().as_deref().and_then(LayoutChoice::parse).unwrap_or_default();
                this.choose_layout(choice);
            }
        ));
        header.pack_end(&self.layout_switch);
        view.add_top_bar(&header);
        self.hold_banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if let Some(parent) = this.parent.upgrade() {
                    parent.resume_call();
                }
            }
        ));
        view.add_top_bar(&self.hold_banner);
        view.set_content(Some(&column));
        // The chat panel at the window's end, beside the stage and its controls, each with a header of its own.
        self.split.set_content(Some(&view));
        self.window.set_content(Some(&self.split));
        self.split.bind_property("show-sidebar", &self.chat_button, "active").bidirectional().sync_create().build();
        self.split.connect_show_sidebar_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.chat_toggled()
        ));
        self.window.connect_focus_widget_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |window| {
                let inside = this.chat.borrow().as_ref().is_some_and(|chat| gtk::prelude::RootExt::focus(window).is_some_and(|focus| focus.is_ancestor(chat.widget())));
                this.focus_in_chat_before.set(this.focus_in_chat_now.replace(inside));
            }
        ));
        for notify in ["visible", "suspended"] {
            self.window.connect_notify_local(Some(notify), glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| this.follow_chat_shown()
            ));
        }
        self.window.insert_action_group("call", Some(&self.actions));
        // One's own corner tile follows the window's size (its height; its width follows the camera's shape), and a
        // narrow window stacks the tiles one to a line.
        // Below 880 points (the controls and the narrowest panel side by side) the chat panel goes over the stage
        // rather than beside it; added first, as the last breakpoint that applies wins, so the narrow one, which does
        // the same, comes after it.
        let middle = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 880sp").expect("a valid condition"));
        middle.add_setter(&self.split, "collapsed", Some(&true.to_value()));
        self.window.add_breakpoint(middle.clone());
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 600sp").expect("a valid condition"));
        narrow.add_setter(&self.split, "collapsed", Some(&true.to_value()));
        // Widened past them, the panel stays as it was over the stage: libadwaita would open it, as a sidebar.
        for breakpoint in [&middle, &narrow] {
            breakpoint.connect_unapply(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    let shown = this.split.shows_sidebar();
                    let weak = Rc::downgrade(&this);
                    glib::idle_add_local_once(move || {
                        if let Some(this) = weak.upgrade() {
                            this.split.set_show_sidebar(shown);
                        }
                    });
                }
            ));
        }
        let wide = adw::Breakpoint::new(adw::BreakpointCondition::parse("min-width: 1280sp").expect("a valid condition"));
        for (breakpoint, is_narrow, height) in [(&narrow, true, 90), (&wide, false, 180)] {
            breakpoint.connect_apply(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    this.narrow.set(is_narrow);
                    this.corner_height.set(height);
                    this.size_corner();
                    this.arrange();
                }
            ));
            breakpoint.connect_unapply(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    this.narrow.set(false);
                    this.corner_height.set(135);
                    this.size_corner();
                    this.arrange();
                }
            ));
            self.window.add_breakpoint(breakpoint.clone());
        }
        // Full screen (F11): the header goes, the stage and the controls stay.
        self.window.connect_fullscreened_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |window| this.view.set_reveal_top_bars(!window.is_fullscreen())
        ));
        // Talk's own keys in a call: M mutes, V turns the camera on or off, R raises the hand. The call window has no
        // text field of its own; Go To or another dialog over it may have one, and while one shows, or a text field
        // has the focus, the keys are left to it. F11 is full screen, as in GNOME's own apps; Escape leaves it, or
        // else takes a tile clicked onto the stage back. The layout's: L switches the grid and the speaker view, P
        // pins who speaks (or unpins), S goes through the shared screens, Page Up and Page Down turn the grid's pages.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            mute,
            #[weak]
            camera,
            #[weak]
            hand,
            #[weak(rename_to = window)]
            self.window,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                if modifiers.intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK | gtk::gdk::ModifierType::SUPER_MASK) {
                    return glib::Propagation::Proceed;
                }
                // F9 shows and hides the chat, GNOME's key for a window's side pane, from its message field too.
                if key == gtk::gdk::Key::F9 && window.visible_dialog().is_none() {
                    this.toggle_chat();
                    return glib::Propagation::Stop;
                }
                // The chat panel's keys are its own: a letter typed on a message goes to its message field.
                if window.visible_dialog().is_some() || crate::util::text_has_focus(&window) || this.focus_in_chat() {
                    return glib::Propagation::Proceed;
                }
                match key {
                    gtk::gdk::Key::F11 => {
                        window.set_fullscreened(!window.is_fullscreen());
                        return glib::Propagation::Stop;
                    }
                    gtk::gdk::Key::Escape if window.is_fullscreen() => {
                        window.unfullscreen();
                        return glib::Propagation::Stop;
                    }
                    gtk::gdk::Key::Escape if this.compact_on.get() => {
                        this.leave_compact();
                        return glib::Propagation::Stop;
                    }
                    gtk::gdk::Key::Escape => {
                        if this.layout.borrow_mut().back() {
                            this.arrange();
                            return glib::Propagation::Stop;
                        }
                        return glib::Propagation::Proceed;
                    }
                    _ => {}
                }
                match key.to_lower() {
                    gtk::gdk::Key::l => {
                        let choice = this.layout.borrow().choice.other();
                        this.choose_layout(choice);
                        this.show_choice();
                        return glib::Propagation::Stop;
                    }
                    gtk::gdk::Key::p => {
                        let tiles = this.layout_tiles();
                        if this.layout.borrow_mut().pin_speaker(&tiles) {
                            this.arrange();
                        }
                        return glib::Propagation::Stop;
                    }
                    gtk::gdk::Key::s => {
                        let tiles = this.layout_tiles();
                        if this.layout.borrow_mut().next_share(&tiles) {
                            this.arrange();
                        }
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
                let button = match key.to_lower() {
                    gtk::gdk::Key::m => &mute,
                    gtk::gdk::Key::v if camera.is_sensitive() => &camera,
                    gtk::gdk::Key::r => &hand,
                    _ => return glib::Propagation::Proceed,
                };
                button.set_active(!button.is_active());
                glib::Propagation::Stop
            }
        ));
        self.window.add_controller(keys);
        crate::util::track_keys(&self.window);
        // Page Up and Page Down are caught on the way in: the grid's scroller would take them otherwise.
        let pages = gtk::EventControllerKey::new();
        pages.set_propagation_phase(gtk::PropagationPhase::Capture);
        pages.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                let forward = match key {
                    gtk::gdk::Key::Page_Down => true,
                    gtk::gdk::Key::Page_Up => false,
                    _ => return glib::Propagation::Proceed,
                };
                if modifiers.intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK | gtk::gdk::ModifierType::SUPER_MASK) || this.pages.get() < 2 {
                    return glib::Propagation::Proceed;
                }
                this.turn_page(forward);
                glib::Propagation::Stop
            }
        ));
        self.window.add_controller(pages);
        self.push_to_talk_keys();
        glib::timeout_add_seconds_local(1, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                // Ended, the subtitle says so rather than counting on.
                if let (Some(since), true, false) = (this.connected_at.get(), this.running.load(Ordering::Relaxed), this.reconnecting.get()) {
                    this.title.set_subtitle(&mini_call::length(since.elapsed().as_secs()));
                }
                // The active speaker's hold runs on time: one tile may change hands without an event.
                if this.compact_on.get() {
                    this.arrange();
                }
                let change = this.muted_notice.borrow_mut().tick(this.now_ms());
                this.show_muted_notice(change);
                glib::ControlFlow::Continue
            }
        ));
        // However the window closes (Leave Call, its close button, Ctrl+W, the main window replacing it), the call
        // is hung up: at once here, then the server is told.
        self.window.connect_close_request(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                this.closed.set(true);
                this.close_chat();
                if let Some(prejoin) = this.prejoin.borrow_mut().take() {
                    prejoin.close();
                }
                let windows: Vec<_> = this.share_windows.borrow_mut().drain().map(|(_, window)| window).collect();
                for window in windows {
                    window.close();
                }
                match this.parent.upgrade() {
                    Some(parent) => parent.hang_up(this.generation),
                    None => {
                        if let Some((call, _)) = this.tear_down() {
                            call.leave(&IntentTicket::person(), false);
                        }
                    }
                }
                glib::Propagation::Proceed
            }
        ));
    }

    /// The window's actions: a stateful one per kind of device (its state the chosen name, empty for the system's
    /// default), and ending the call for everyone (enabled once in the call).
    fn add_actions(self: &Rc<Self>) {
        let Some(parent) = self.parent.upgrade() else { return };
        let settings = parent.store.settings();
        for (name, kind, current) in [("microphone", DeviceKind::Microphone, settings.microphone), ("speakers", DeviceKind::Speakers, settings.speakers), ("camera", DeviceKind::Camera, settings.camera)] {
            let action = gio::SimpleAction::new_stateful(name, Some(glib::VariantTy::STRING), &current.to_variant());
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |action, parameter| {
                    let Some(chosen) = parameter.and_then(|value| value.get::<String>()) else { return };
                    action.set_state(&chosen.to_variant());
                    this.switch_device(kind, chosen);
                }
            ));
            self.actions.add_action(&action);
        }
        // A tile's menu, by the tile's key: onto the stage and back, pin and unpin, a share in a window of its own.
        let tile_actions: [(&str, TileHandler); 3] = [
            ("stage", |this, key| {
                this.layout.borrow_mut().click(key);
                this.arrange();
            }),
            ("pin", |this, key| {
                this.layout.borrow_mut().toggle_pin(key);
                this.arrange();
            }),
            ("pop-out", |this, key| this.pop_out(key)),
        ];
        for (name, act) in tile_actions {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, parameter| {
                    if let Some(key) = parameter.and_then(|value| value.get::<String>()) {
                        act(&this, &key);
                    }
                }
            ));
            self.actions.add_action(&action);
        }
        // The view's menu: what is hidden (the participants without video kept for the conversation), and where the
        // strip goes (the setting Preferences has too).
        let (hide_without_video, hide_own, strip) = {
            let layout = self.layout.borrow();
            (layout.hide_without_video, layout.hide_own, layout.strip)
        };
        for (name, on) in [("hide-without-video", hide_without_video), ("hide-own", hide_own)] {
            let action = gio::SimpleAction::new_stateful(name, None, &on.to_variant());
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |action, _| {
                    let on = !action.state().and_then(|state| state.get::<bool>()).unwrap_or(false);
                    action.set_state(&on.to_variant());
                    {
                        let mut layout = this.layout.borrow_mut();
                        if name == "hide-own" {
                            layout.hide_own = on;
                        } else {
                            layout.hide_without_video = on;
                        }
                    }
                    if name != "hide-own" {
                        this.remember_layout();
                    }
                    this.arrange();
                }
            ));
            self.actions.add_action(&action);
        }
        let placement = gio::SimpleAction::new_stateful("strip", Some(glib::VariantTy::STRING), &strip.key().to_variant());
        placement.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, parameter| {
                let Some(key) = parameter.and_then(|value| value.get::<String>()) else { return };
                action.set_state(&key.to_variant());
                this.layout.borrow_mut().strip = StripPlacement::parse(&key);
                if let Some(parent) = this.parent.upgrade() {
                    let mut settings = parent.store.settings();
                    settings.call_strip = key;
                    let _ = parent.store.save_settings(&settings);
                }
                this.arrange();
            }
        ));
        self.actions.add_action(&placement);
        let end = gio::SimpleAction::new("end-for-everyone", None);
        end.set_enabled(false);
        end.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.confirm_end_for_everyone()
        ));
        self.actions.add_action(&end);
    }

    fn action(&self, name: &str) -> gio::SimpleAction {
        self.actions.lookup_action(name).and_downcast::<gio::SimpleAction>().expect("the call window's own action")
    }

    /// The person chose a device: kept for the next call (the same setting as Preferences'), and switched to now,
    /// only that device's pipeline starting again.
    fn switch_device(&self, kind: DeviceKind, chosen: String) {
        if let Some(parent) = self.parent.upgrade() {
            let mut settings = parent.store.settings();
            match kind {
                DeviceKind::Microphone => settings.microphone = chosen.clone(),
                DeviceKind::Speakers => settings.speakers = chosen.clone(),
                DeviceKind::Camera => settings.camera = chosen.clone(),
            }
            let _ = parent.store.save_settings(&settings);
        }
        let device = (!chosen.is_empty()).then_some(chosen);
        match kind {
            DeviceKind::Microphone | DeviceKind::Speakers => {
                if let Some(switch) = self.audio_switch.borrow().as_ref() {
                    let _ = switch.send(if kind == DeviceKind::Microphone { AudioSwitch::Microphone(device) } else { AudioSwitch::Speakers(device) });
                }
            }
            DeviceKind::Camera => {
                if let Ok(mut camera) = self.camera_device.lock() {
                    *camera = device;
                }
                self.camera_changes.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Reads the devices (GStreamer's device monitor, off the window's thread) into the menus: "System Default", then
    /// each by name, as radio items of the device's action.
    fn list_devices(self: &Rc<Self>) {
        tasks::run(
            async {
                tokio::task::spawn_blocking(|| [DeviceKind::Microphone, DeviceKind::Speakers, DeviceKind::Camera].map(|kind| vox_linux::media::devices(kind).into_iter().map(|device| device.name).collect::<Vec<_>>()))
                    .await
                    .unwrap_or_default()
            },
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |[microphones, speakers, cameras]: [Vec<String>; 3]| {
                    let section = |title: &str, action: &str, names: &[String]| {
                        let section = gio::Menu::new();
                        section.append_item(&crate::menus::item(tr("System Default"), &format!("call.{action}"), Some(&"".to_variant())));
                        let mut seen = std::collections::HashSet::new();
                        for name in names.iter().filter(|name| seen.insert(name.as_str())) {
                            // A menu's label takes an underscore as its mnemonic's mark: doubled, it shows as itself.
                            section.append_item(&crate::menus::item(&name.replace('_', "__"), &format!("call.{action}"), Some(&name.to_variant())));
                        }
                        gio::MenuItem::new_section(Some(title), &section)
                    };
                    this.microphone_menu.remove_all();
                    this.microphone_menu.append_item(&section(tr("Microphone"), "microphone", &microphones));
                    this.microphone_menu.append_item(&section(tr("Speakers"), "speakers", &speakers));
                    this.camera_menu.remove_all();
                    this.camera_menu.append_item(&section(tr("Camera"), "camera", &cameras));
                }
            ),
        );
    }

    /// Asks before ending the call for everyone, as it disconnects them all.
    fn confirm_end_for_everyone(self: &Rc<Self>) {
        // Translators: asked before ending a call for everyone, which may be asked from Go To. {name} is the
        // conversation's.
        let heading = fill(tr("End the Call in “{name}” for Everyone?"), &[("name", &self.title.title())]);
        let dialog = adw::AlertDialog::new(Some(&heading), Some(tr("Everyone is disconnected and the call ends.")));
        dialog.add_responses(&[("cancel", tr("Cancel")), ("end", tr("End Call"))]);
        dialog.set_response_appearance("end", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(Some("end"), glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                if let Some(parent) = this.parent.upgrade() {
                    parent.end_call_for_everyone(this.generation);
                }
            }
        ));
        dialog.present(Some(&self.window));
    }

    /// Shows a user's picture on a tile, fetched once per user.
    fn load_avatar(&self, tile: &Tile, user: &str) {
        if user.is_empty() || *tile.user.borrow() == user {
            return;
        }
        *tile.user.borrow_mut() = user.to_string();
        let (client, user) = (self.session_client.clone(), user.to_string());
        let dark = adw::StyleManager::default().is_dark();
        let avatar = tile.avatar.clone();
        tasks::run(async move { client.user_avatar(&user, 192, dark).await.ok() }, move |bytes: Option<Vec<u8>>| {
            if let Some(texture) = bytes.and_then(|bytes| crate::util::texture(&bytes)) {
                avatar.set_custom_image(Some(&texture));
            }
        });
    }

    /// The media thread: microphone frames to the call, mixed speaker frames back, and the camera. A device chosen
    /// during the call starts only its own pipeline again.
    fn start_media(self: &Rc<Self>, call: Arc<Call>, parent: &Window) {
        let settings = parent.store.settings();
        let chosen = |name: &str| (!name.is_empty()).then(|| name.to_string());
        let (microphone_device, speakers_device) = (chosen(&settings.microphone), chosen(&settings.speakers));
        let noise_suppression = settings.noise_suppression_on();
        let echo_cancellation = settings.echo_cancellation;
        let running = self.running.clone();
        let audio_held = self.held.clone();
        let audio_call = call.clone();
        let (problem_tx, problem_rx) = async_channel::unbounded::<Problem>();
        let audio_problem = problem_tx.clone();
        let (switch_tx, switches) = std::sync::mpsc::channel::<AudioSwitch>();
        *self.audio_switch.borrow_mut() = Some(switch_tx);
        std::thread::spawn(move || {
            let runtime = tasks::runtime();
            let (microphone_source, speaker_sink) = (std::env::var("VOX_NUBIS_MICROPHONE").ok(), std::env::var("VOX_NUBIS_SPEAKER").ok());
            let open_microphone = |device: Option<&str>| match vox_linux::media::microphone_from(microphone_source.as_deref(), device) {
                Ok(microphone) => Some(microphone),
                Err(error) => {
                    log::warn!("no microphone: {error}");
                    // Translators: in a call's window when the microphone or the speakers could not start.
                    let _ = audio_problem.send_blocking(Problem::Audio(tr("The microphone could not be opened.").to_string()));
                    None
                }
            };
            let open_speaker = |device: Option<&str>| match vox_linux::media::Speaker::start_on(speaker_sink.as_deref(), device) {
                Ok(speaker) => Some(speaker),
                Err(error) => {
                    log::warn!("no speakers: {error}");
                    let _ = audio_problem.send_blocking(Problem::Audio(tr("The speakers could not be opened.").to_string()));
                    None
                }
            };
            let (mut microphone_device, mut speakers_device) = (microphone_device, speakers_device);
            let mut microphone = open_microphone(microphone_device.as_deref());
            let mut speaker = open_speaker(speakers_device.as_deref());
            // What cancels the echo, for the journal: AEC3 unless the person turned it off, and PipeWire's echo-cancel
            // before it where it serves this microphone and these speakers.
            let follow_devices = |microphone_device: Option<&str>, speakers_device: Option<&str>| {
                let system = microphone_source.is_none() && speaker_sink.is_none() && vox_linux::media::system_cancels_echo(microphone_device, speakers_device);
                let echo = match (echo_cancellation, system) {
                    (true, true) => "AEC3 after PipeWire's echo-cancel",
                    (true, false) => "AEC3",
                    (false, true) => "off (PipeWire's echo-cancel only)",
                    (false, false) => "off",
                };
                glib::g_info!("vox-nubis", "audio: echo cancellation {echo}, noise suppression {}", if noise_suppression { "RNNoise" } else { "off" });
            };
            follow_devices(microphone_device.as_deref(), speakers_device.as_deref());
            // What the call built, which says whether AEC3 really runs (the module may fail to start).
            glib::g_info!("vox-nubis", "audio: the microphone goes through {}", runtime.block_on(audio_call.audio_chain()));
            // A recording of the far end, the microphone and what is sent, for a real room's check
            // (docs/echo-test-plan.md).
            if let Some(folder) = std::env::var_os("VOX_NUBIS_AUDIO_DUMP") {
                match runtime.block_on(audio_call.record_audio(std::path::Path::new(&folder))) {
                    Ok(()) => glib::g_info!("vox-nubis", "audio: recording to {}", std::path::Path::new(&folder).display()),
                    Err(error) => glib::g_warning!("vox-nubis", "audio: no recording: {error}"),
                }
            }
            let mut frames_since_report = 0u32;
            let mut was_held = false;
            while running.load(Ordering::Relaxed) {
                // On hold the microphone and the speakers are let go, and open again as it is resumed.
                if audio_held.load(Ordering::Relaxed) {
                    if !was_held {
                        was_held = true;
                        drop(microphone.take());
                        drop(speaker.take());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                if was_held {
                    was_held = false;
                    microphone = open_microphone(microphone_device.as_deref());
                    speaker = open_speaker(speakers_device.as_deref());
                }
                // The old device is let go before the new one opens, as some open only once.
                let mut switched = false;
                while let Ok(switch) = switches.try_recv() {
                    switched = true;
                    match switch {
                        AudioSwitch::Microphone(device) => {
                            drop(microphone.take());
                            microphone = open_microphone(device.as_deref());
                            microphone_device = device;
                        }
                        AudioSwitch::Speakers(device) => {
                            drop(speaker.take());
                            speaker = open_speaker(device.as_deref());
                            speakers_device = device;
                        }
                    }
                }
                if switched {
                    follow_devices(microphone_device.as_deref(), speakers_device.as_deref());
                }
                // What AEC3 finds of the echo, every half minute, for the journal: its delay and how much it takes off.
                frames_since_report += 1;
                if frames_since_report >= 3000 {
                    frames_since_report = 0;
                    if let Some(report) = runtime.block_on(audio_call.echo_report()) {
                        let show = |value: Option<f64>| value.map_or("-".to_string(), |value| format!("{value:.1} dB"));
                        glib::g_info!("vox-nubis", "audio: AEC3 delay {}, echo return loss {}, ERLE {}", report.delay_ms.map_or("-".to_string(), |delay| format!("{delay} ms")), show(report.echo_return_loss), show(report.erle));
                    }
                }
                // The microphone sets the pace; without one, a 10 ms clock does.
                match &microphone {
                    Some((_, frames)) => match frames.recv_timeout(Duration::from_millis(50)) {
                        Ok(frame) => {
                            let _ = runtime.block_on(audio_call.push_microphone(&frame));
                        }
                        Err(_) => continue,
                    },
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
                let played = runtime.block_on(audio_call.pull_speaker());
                if let Some(speaker) = speaker.as_mut() {
                    let _ = speaker.push(&played);
                }
            }
        });
        {
            let running = self.running.clone();
            let camera_on = self.camera_on.clone();
            let camera_held = self.held.clone();
            let (camera_device, camera_changes) = (self.camera_device.clone(), self.camera_changes.clone());
            let (own_tx, own_rx) = async_channel::bounded::<vox_linux::media::CameraFrame>(1);
            std::thread::spawn(move || {
                let runtime = tasks::runtime();
                let source = std::env::var("VOX_NUBIS_CAMERA").ok();
                // The camera runs only while it is on: turned off, its capture stops and its light goes out
                // (PRINCIPLES.md, 6).
                let mut capture: Option<(vox_linux::media::Running, std::sync::mpsc::Receiver<vox_linux::media::CameraFrame>)> = None;
                let mut opened = camera_changes.load(Ordering::Relaxed);
                let mut last_picture = std::time::Instant::now();
                // A camera that did not start or stopped: off until the person turns it on again, or chooses another,
                // with plain words in the window and the reason in the log.
                let give_up = |error: vox_linux::media::MediaError, device: Option<&str>| {
                    log::warn!("camera: {}: {error}", device.unwrap_or("the system's default"));
                    camera_on.store(false, Ordering::Relaxed);
                    let _ = problem_tx.send_blocking(Problem::Camera(camera_problem(&error)));
                };
                while running.load(Ordering::Relaxed) {
                    if !camera_on.load(Ordering::Relaxed) || camera_held.load(Ordering::Relaxed) {
                        capture = None;
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    // Another camera chosen: this one stops and that one starts, at the same size, so the encoder
                    // and the connections go on as they were.
                    let wanted = camera_changes.load(Ordering::Relaxed);
                    if wanted != opened {
                        capture = None;
                        opened = wanted;
                    }
                    if capture.is_none() {
                        let device = camera_device.lock().ok().and_then(|device| device.clone());
                        glib::g_info!("vox-nubis", "camera: starting {}", device.as_deref().unwrap_or("the system's default"));
                        // In a Flatpak the camera comes through the Camera portal, asked as the camera turns on
                        // (GNOME asks the person once).
                        let remote = match source.is_none() && vox_linux::media::camera_through_portal() {
                            true => runtime.block_on(vox_linux::media::camera_portal()).map(Some),
                            false => Ok(None),
                        };
                        match remote.and_then(|remote| vox_linux::media::camera_from(source.as_deref(), device.as_deref(), remote, 640, 360)) {
                            Ok(camera) => {
                                capture = Some(camera);
                                last_picture = std::time::Instant::now();
                            }
                            Err(error) => {
                                give_up(error, device.as_deref());
                                continue;
                            }
                        }
                    }
                    let Some((camera, frames)) = &capture else { continue };
                    // Unplugged, taken or hung: said, rather than a picture that stands still.
                    if let Some(trouble) = camera.trouble().or_else(|| vox_linux::media::stalled(last_picture)) {
                        // Said first: a camera that went away may take its time to stop.
                        give_up(trouble, camera_device.lock().ok().and_then(|device| device.clone()).as_deref());
                        if let Some((camera, _)) = capture.take() {
                            std::thread::spawn(move || drop(camera));
                        }
                        continue;
                    }
                    let Ok(frame) = frames.recv_timeout(Duration::from_millis(200)) else { continue };
                    last_picture = std::time::Instant::now();
                    if let Ok(picture) = vox_call::video::I420Frame::new(frame.width, frame.height, frame.data.clone()) {
                        let _ = runtime.block_on(call.push_camera(&picture));
                    }
                    let _ = own_tx.try_send(frame);
                }
            });
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                while let Ok(frame) = own_rx.recv().await {
                    let Some(this) = weak.upgrade() else { break };
                    // The camera's own picture is I420 already: drawn as received pictures are, without a second
                    // conversion where GTK takes YUV.
                    // The corner tile takes the camera's shape.
                    let aspect = f64::from(frame.width) / f64::from(frame.height.max(1));
                    if (aspect - this.own_aspect.get()).abs() > 0.01 {
                        this.own_aspect.set(aspect);
                        this.size_corner();
                    }
                    let (texture, rung) = this.video.i420_texture(vox_call::video::I420Frame { width: frame.width, height: frame.height, data: frame.data });
                    this.log_once(format!("video: own camera drawn with {}", rung.describe()));
                    this.own_tile.picture.set_paintable(Some(&texture));
                    // A picture still queued when the camera went off is not shown.
                    if this.camera_on.load(Ordering::Relaxed) {
                        this.own_tile.picture.set_visible(true);
                        this.own_tile.avatar.set_visible(false);
                    }
                    if CAMERA_PROBLEMS.iter().any(|problem| tr(problem) == this.status.label().as_str()) {
                        this.status.set_label("");
                    }
                }
            });
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(problem) = problem_rx.recv().await {
                let Some(this) = weak.upgrade() else { break };
                match problem {
                    Problem::Audio(problem) => this.status.set_label(&problem),
                    // No camera after all: plain words in the window, and the button turns off rather than looking
                    // switched on; another camera can be chosen, or it can be tried again.
                    Problem::Camera(problem) => {
                        this.status.set_label(problem);
                        if let Some(camera) = this.camera_button.borrow().as_ref() {
                            camera.set_active(false);
                        }
                    }
                }
            }
        });
    }

    /// Asks GNOME which screen or window to share (its own chooser), then sends it as the call's screen stream.
    fn start_screen_share(self: &Rc<Self>, button: &gtk::ToggleButton) {
        tasks::run(vox_linux::media::choose_screen(), glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            button,
            move |result| {
                let share = match result {
                    // Chosen after the window closed: dropped, which ends the portal's session.
                    Ok(_) if !this.open.get() => {
                        button.set_active(false);
                        return;
                    }
                    Ok(share) => share,
                    Err(error) => {
                        log::warn!("screen sharing: {error}");
                        // Translators: in a call's window when sharing the screen failed (or the person cancelled it).
                        this.status.set_label(tr("Screen sharing did not start."));
                        button.set_active(false);
                        return;
                    }
                };
                let Some(call) = this.call.borrow().clone() else { return };
                let frames = match vox_linux::media::screen_frames(&share, 1280, 720) {
                    Ok(frames) => frames,
                    Err(error) => {
                        log::warn!("screen sharing: {error}");
                        this.status.set_label(tr("Screen sharing did not start."));
                        button.set_active(false);
                        return;
                    }
                };
                call.set_screen_share(true);
                let flowing = Arc::new(AtomicBool::new(true));
                let running = flowing.clone();
                // One's own share previewed in the Compact View, a few pictures a second while it shows.
                let (preview_tx, preview_rx) = async_channel::bounded::<vox_linux::media::CameraFrame>(1);
                let preview_wanted = this.compact.preview_wanted.clone();
                std::thread::spawn(move || {
                    let (_capture, frames) = frames;
                    let runtime = tasks::runtime();
                    let every = Duration::from_millis(mini_call::OWN_SHARE_EVERY_MS);
                    let mut previewed: Option<std::time::Instant> = None;
                    while running.load(Ordering::Relaxed) {
                        let Ok(frame) = frames.recv_timeout(Duration::from_millis(200)) else { continue };
                        if preview_wanted.load(Ordering::Relaxed) && previewed.is_none_or(|at| at.elapsed() >= every) {
                            previewed = Some(std::time::Instant::now());
                            let _ = preview_tx.try_send(vox_linux::media::CameraFrame { width: frame.width, height: frame.height, data: frame.data.clone() });
                        }
                        if let Ok(picture) = vox_call::video::I420Frame::new(frame.width, frame.height, frame.data) {
                            let _ = runtime.block_on(call.push_screen(&picture));
                        }
                    }
                });
                let weak = Rc::downgrade(&this);
                glib::spawn_future_local(async move {
                    while let Ok(frame) = preview_rx.recv().await {
                        let Some(this) = weak.upgrade() else { return };
                        let aspect = f64::from(frame.width) / f64::from(frame.height.max(1));
                        let (texture, _) = this.video.i420_texture(vox_call::video::I420Frame { width: frame.width, height: frame.height, data: frame.data });
                        this.compact.show_own_share(Some((&texture, aspect)));
                    }
                    // The share ended: its thread let go of the sender.
                    if let Some(this) = weak.upgrade() {
                        this.compact.show_own_share(None);
                    }
                });
                // GNOME's own Stop (its top bar's sharing indicator) ends the share as ours does.
                let mut share = share;
                if let Some(closed) = share.take_closed() {
                    tasks::run(async move { closed.await.is_ok() }, glib::clone!(
                        #[weak]
                        button,
                        move |ended_by_system| {
                            if ended_by_system {
                                button.set_active(false);
                            }
                        }
                    ));
                }
                let shared = match share.source {
                    vox_linux::media::SharedSource::Screen => call_basics::Shared::Screen,
                    vox_linux::media::SharedSource::Window => call_basics::Shared::Window(None),
                };
                *this.screen.borrow_mut() = Some((share, flowing));
                this.shrink_for_sharing(&shared);
            }
        ));
    }

    fn stop_screen_share(&self) {
        if let Some((share, flowing)) = self.screen.borrow_mut().take() {
            flowing.store(false, Ordering::Relaxed);
            drop(share);
        }
        if let Some(call) = self.call.borrow().as_ref() {
            call.set_screen_share(false);
        }
        self.grow_after_sharing();
    }

    /// Sharing started: the full view says what is shared, with Stop, and the window goes to the Compact View, out of
    /// the way of what is shown (GNOME lets no app keep a window on top, so it is only smaller, wherever the person
    /// puts it, or kept on top with the window menu's Always on Top).
    fn shrink_for_sharing(self: &Rc<Self>, shared: &call_basics::Shared) {
        if self.closed.get() {
            return;
        }
        *self.shared.borrow_mut() = Some(shared.title());
        self.sharing_label.set_label(&shared.title());
        self.sharing_label.set_visible(true);
        self.stop_sharing.set_visible(true);
        self.compact.stop.set_visible(true);
        if !self.compact_on.get() {
            self.enter_compact(true);
        }
        self.show_compact_state();
    }

    /// Sharing stopped: Stop goes, and a Compact View that sharing brought goes with it.
    fn grow_after_sharing(&self) {
        if self.shared.borrow_mut().take().is_none() {
            return;
        }
        self.sharing_label.set_visible(false);
        self.stop_sharing.set_visible(false);
        self.compact.stop.set_visible(false);
        if self.compact_by_sharing.get() {
            self.leave_compact();
        }
        self.show_compact_state();
    }

    /// The Compact View's controls follow the call's own: the same toggles, bound both ways, so a key, the full view
    /// or the top bar icon's menu and the compact view's buttons always agree.
    fn wire_compact(self: &Rc<Self>, camera: &gtk::ToggleButton, share: &gtk::ToggleButton) {
        let compact = self.compact.clone();
        for (full, small) in [(&self.mute_button, &compact.mute), (camera, &compact.camera), (&self.hand_button, &compact.hand)] {
            full.bind_property("active", small, "active").bidirectional().sync_create().build();
            full.bind_property("sensitive", small, "sensitive").sync_create().build();
            full.bind_property("icon-name", small, "icon-name").sync_create().build();
            full.bind_property("tooltip-text", small, "tooltip-text").sync_create().build();
        }
        compact.stop.connect_clicked(glib::clone!(
            #[weak]
            share,
            move |_| share.set_active(false)
        ));
        compact.back.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.leave_compact()
        ));
        compact.leave.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.close_window()
        ));
        // The unread badge opens the call's chat: the full view, with its chat panel.
        compact.unread.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.leave_compact();
                this.split.set_show_sidebar(true);
            }
        ));
        let stage = &self.stage_overlay;
        stage.add_overlay(&compact.top);
        stage.set_measure_overlay(&compact.top, false);
        stage.add_overlay(&compact.revealer);
        stage.set_measure_overlay(&compact.revealer, false);
        stage.add_overlay(&compact.own_share);
        stage.set_measure_overlay(&compact.own_share, false);
        let placed = Rc::downgrade(&compact);
        stage.connect_get_child_position(move |stage, widget| {
            let compact = placed.upgrade()?;
            (widget == compact.own_share.upcast_ref::<gtk::Widget>()).then(|| compact.own_share_place(stage.width()))
        });
        // The whole window drags in the Compact View, as its header is hidden; a double click goes back to the full
        // view.
        let drag = gtk::GestureDrag::builder().button(gtk::gdk::BUTTON_PRIMARY).build();
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |gesture, dx, dy| {
                if !this.compact_on.get() || dx.hypot(dy) < 6.0 {
                    return;
                }
                let (Some(device), Some((x, y))) = (gesture.device(), gesture.start_point()) else { return };
                let Some(surface) = this.window.surface() else { return };
                let Ok(toplevel) = surface.downcast::<gtk::gdk::Toplevel>() else { return };
                // The stage's point in the window's surface, where the move starts.
                let (native_x, native_y) = this.window.surface_transform();
                let Some(point) = this.stage_overlay.compute_point(&this.window, &gtk::graphene::Point::new(x as f32, y as f32)) else { return };
                gesture.set_state(gtk::EventSequenceState::Claimed);
                toplevel.begin_move(&device, gtk::gdk::BUTTON_PRIMARY as i32, f64::from(point.x()) + native_x, f64::from(point.y()) + native_y, gesture.current_event_time());
                gesture.reset();
            }
        ));
        stage.add_controller(drag);
        let double = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_PRIMARY).build();
        double.connect_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, presses, _, _| {
                if presses == 2 && this.compact_on.get() {
                    this.leave_compact();
                }
            }
        ));
        stage.add_controller(double);
        // The controls show with the pointer, a key or the window coming forward, and go a while after.
        // Only a pointer that moved: GTK also reports motion where it stood when the widgets under it change (the
        // video's tiles), which would keep the controls up for good.
        let motion = gtk::EventControllerMotion::new();
        let last = std::cell::Cell::new((f64::NAN, f64::NAN));
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, x, y| {
                let (was_x, was_y) = last.replace((x, y));
                if (x - was_x).abs() >= 1.0 || (y - was_y).abs() >= 1.0 || was_x.is_nan() {
                    if this.compact_on.get() {
                        this.compact.show_controls();
                    } else {
                        this.show_controls();
                    }
                }
            }
        ));
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.compact.hide_now()
        ));
        self.window.add_controller(motion);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _, _| {
                this.keyboard_used.set(true);
                if this.compact_on.get() {
                    this.compact.show_controls();
                } else {
                    this.show_controls();
                }
                glib::Propagation::Proceed
            }
        ));
        self.window.add_controller(keys);
        let clicks = gtk::GestureClick::new();
        clicks.set_button(0);
        clicks.set_propagation_phase(gtk::PropagationPhase::Capture);
        clicks.connect_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _, _| this.keyboard_used.set(false)
        ));
        self.window.add_controller(clicks);
        self.window.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |window| {
                if window.is_active() && this.compact_on.get() {
                    this.compact.show_controls();
                } else if window.is_active() {
                    this.show_controls();
                }
            }
        ));
    }

    /// The Compact View: the window small, one tile edge to edge, the header and the controls' bar hidden; from the
    /// header's button, or by itself while sharing (`by_sharing`). The first time ever, a toast says how to keep it on
    /// top, which GNOME leaves to the person (the window menu's Always on Top).
    fn enter_compact(self: &Rc<Self>, by_sharing: bool) {
        if self.compact_on.get() || self.closed.get() {
            return;
        }
        let window = &self.window;
        self.saved_size.set(Some(SavedSize { width: window.width(), height: window.height(), maximized: window.is_maximized(), fullscreen: window.is_fullscreen() }));
        self.compact_on.set(true);
        self.compact_by_sharing.set(by_sharing);
        if window.is_fullscreen() {
            window.unfullscreen();
        }
        if window.is_maximized() {
            window.unmaximize();
        }
        self.view.set_reveal_top_bars(false);
        self.lower.set_visible(false);
        // The chat panel is closed in the Compact View, and opens again with the full view.
        self.chat_before_compact.set(self.split.shows_sidebar());
        self.split.set_show_sidebar(false);
        window.add_css_class("call-compact");
        self.grid.set_margin_start(0);
        self.grid.set_margin_end(0);
        self.grid.set_margin_top(0);
        self.grid.set_margin_bottom(0);
        // Its stage is as small as the tile shown, not as the largest of the stage's pages.
        self.stage.set_vhomogeneous(false);
        self.stage.set_hhomogeneous(false);
        self.waiting_avatar.set_size(64);
        self.compact.set_shown(true);
        self.layout.borrow_mut().compact = true;
        // `arrange` takes the controls out from over the video (`follow_video`).
        self.arrange();
        window.set_default_size(crate::compact::WIDTH, crate::compact::HEIGHT);
        *self.heard.borrow_mut() = self.heard_now();
        self.show_compact_state();
        self.compact.show_controls();
        if let Some(parent) = self.parent.upgrade() {
            let mut settings = parent.store.settings();
            if !settings.told_always_on_top {
                settings.told_always_on_top = true;
                let _ = parent.store.save_settings(&settings);
                // Translators: a toast the first time a call's window goes small; GNOME's window menu (Alt+Space) has
                // Always on Top, which keeps a window over the others.
                // A wrapping label: the compact window is too narrow for the title on one line.
                let words = gtk::Label::builder()
                    .label(tr("To keep it in view, open the window menu (Alt+Space) and choose Always on Top."))
                    .wrap(true)
                    .max_width_chars(30)
                    .justify(gtk::Justification::Center)
                    .build();
                let toast = adw::Toast::builder().custom_title(&words).timeout(8).build();
                self.toasts.add_toast(toast);
            }
        }
    }

    /// Back to the full view (its button, a double click, Escape, or the share that brought it ending): the window's
    /// size (within its monitor), maximized or full screen as it was, and the header and controls again.
    fn leave_compact(&self) {
        if !self.compact_on.replace(false) {
            return;
        }
        self.compact_by_sharing.set(false);
        self.compact.set_shown(false);
        self.window.remove_css_class("call-compact");
        self.lower.set_visible(true);
        self.grid.set_margin_start(12);
        self.grid.set_margin_end(12);
        self.grid.set_margin_top(12);
        self.grid.set_margin_bottom(12);
        self.stage.set_vhomogeneous(true);
        self.stage.set_hhomogeneous(true);
        self.waiting_avatar.set_size(128);
        self.layout.borrow_mut().compact = false;
        if self.closed.get() {
            return;
        }
        if self.chat_before_compact.take() {
            self.split.set_show_sidebar(true);
        }
        self.arrange();
        let saved = self.saved_size.take();
        self.view.set_reveal_top_bars(!saved.is_some_and(|saved| saved.fullscreen));
        if let Some(saved) = saved {
            let monitor = self.window.surface().and_then(|surface| surface.display().monitor_at_surface(&surface)).map(|monitor| (monitor.geometry().width(), monitor.geometry().height()));
            let (width, height) = monitor.map_or((saved.width, saved.height), |monitor| saved.fitting(monitor));
            self.window.set_default_size(width, height);
            if saved.maximized {
                self.window.maximize();
            }
            if saved.fullscreen {
                self.window.fullscreen();
            }
        }
    }

    /// Where the call is, for the Compact View's line.
    fn phase(&self) -> Phase {
        if let Some(ending) = self.ending.borrow().clone() {
            return Phase::Ended(ending);
        }
        if self.reconnecting.get() {
            return Phase::Reconnecting;
        }
        if self.call.borrow().is_none() {
            return Phase::Joining;
        }
        if self.connected_at.get().is_none() { Phase::Connecting } else { Phase::InCall }
    }

    /// What a screen reader is told of now.
    fn heard_now(&self) -> Heard {
        let ended = match self.phase() {
            Phase::Ended(ending) => Some(mini_call::line(&Phase::Ended(ending), None, None, "", false).text),
            _ => None,
        };
        Heard { muted: self.mute_button.is_active(), sharing: self.shared.borrow().clone(), ended, reconnecting: self.reconnecting.get() }
    }

    /// The Compact View's badges and line, as the call is now; a change a screen reader should hear is announced.
    fn show_compact_state(&self) {
        let badges = Badges { muted: self.mute_button.is_active(), hands: self.hands.borrow().order().len(), recording: self.recording_state.get().badge(), unread: self.unread.get() };
        // The line only where it says a state: the stage's name is on its tile already.
        let line = mini_call::line(&self.phase(), self.shared.borrow().as_deref(), Some(""), "", false);
        self.compact.show_state(&badges, Some(&line));
        let now = self.heard_now();
        let said = mini_call::announcement(&self.heard.borrow(), &now);
        *self.heard.borrow_mut() = now;
        if let (Some(said), true) = (said, self.compact_on.get()) {
            self.window.upcast_ref::<gtk::Widget>().announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    /// The call's conversation's unread messages (the main window's list, as it changes): the Compact View's badge.
    pub fn set_unread(&self, count: u32) {
        if self.unread.replace(count) != count {
            self.show_compact_state();
            self.show_chat_state();
        }
    }

    /// Shows or hides the chat panel (its button, F9, Go To).
    pub fn toggle_chat(self: &Rc<Self>) {
        if self.compact_on.get() {
            self.leave_compact();
            self.split.set_show_sidebar(true);
            return;
        }
        self.split.set_show_sidebar(!self.split.shows_sidebar());
    }

    /// Whether the keyboard's focus is in the chat panel.
    fn focus_in_chat(&self) -> bool {
        let chat = self.chat.borrow();
        let Some(chat) = chat.as_ref().filter(|_| self.split.shows_sidebar()) else { return false };
        gtk::prelude::RootExt::focus(&self.window).is_some_and(|focus| focus.is_ancestor(chat.widget()))
    }

    /// Whether the chat panel shows, for Go To.
    pub fn chat_shown(&self) -> bool {
        self.split.shows_sidebar()
    }

    /// The panel opened or closed: its view, made the first time, shows the conversation or stops; the account's
    /// driver hears whether it shows; the focus goes to its message field as it opens, and back to the button as it
    /// closes with the focus in it.
    fn chat_toggled(self: &Rc<Self>) {
        let open = self.split.shows_sidebar();
        if open && self.chat.borrow().is_none() {
            self.make_chat();
        }
        let chat = self.chat.borrow().clone();
        if let Some(chat) = &chat {
            let focus_inside = self.focus_in_chat_now.get() || self.focus_in_chat_before.get();
            chat.set_panel_open(open);
            if open {
                chat.focus_composer();
            } else if focus_inside {
                // Hidden controls take no focus: they show first.
                self.show_controls();
                self.chat_button.grab_focus();
            }
        }
        self.follow_chat_shown();
        self.show_chat_state();
    }

    /// The panel's view: the call's conversation as the list has it, a view of the driver the main window's view
    /// shares when it shows the same conversation.
    fn make_chat(self: &Rc<Self>) {
        let Some(parent) = self.parent.upgrade() else { return };
        let Some(driver) = parent.entry(&vox_core::store::AccountKey::from_kept(self.account_key.as_str())).map(|entry| entry.driver) else { return };
        let (Some(session), Some(conversation)) = (driver.session(), driver.conversation(&self.token)) else { return };
        let chat = crate::conversation::ConversationView::panel(&parent, session, conversation, &self.window);
        self.split.set_sidebar(Some(chat.widget()));
        *self.chat.borrow_mut() = Some(chat);
    }

    /// The panel's view, while it is made, for the main window to keep up to date (its conversation, the clock).
    pub fn chat(&self) -> Option<Rc<crate::conversation::ConversationView>> {
        self.chat.borrow().clone()
    }

    /// Closes the panel's view with the window or the app; done once its conversation's signaling session left, for
    /// Quit to wait on.
    pub fn close_chat(&self) -> Option<impl std::future::Future<Output = ()> + 'static> {
        let chat = self.chat.borrow_mut().take()?;
        chat.close();
        self.follow_chat_shown();
        Some(chat.left())
    }

    /// No notification alerts about the call's conversation while the panel shows it in a window that shows; showing
    /// it takes its notifications off the desktop (`AccountDriver::set_beside`).
    fn follow_chat_shown(&self) {
        let shown = self.chat.borrow().is_some() && self.split.shows_sidebar() && self.window.is_visible() && !self.window.is_suspended() && !self.closed.get();
        if !shown && !self.beside_told.get() {
            return;
        }
        self.beside_told.set(shown);
        if let Some(parent) = self.parent.upgrade() {
            if let Some(driver) = parent.entry(&vox_core::store::AccountKey::from_kept(self.account_key.as_str())).map(|entry| entry.driver) {
                let withdraw = driver.set_beside(shown.then_some(self.token.as_str()));
                parent.withdraw_notifications(&driver, &withdraw);
            }
        }
    }

    /// The Chat button's tooltip and unread count: the count while the panel is hidden, as the conversation list
    /// counts it.
    fn show_chat_state(&self) {
        let open = self.split.shows_sidebar();
        // Translators: the call window's button that shows or hides the side panel with the call's conversation; F9 is
        // its key.
        self.chat_button.set_tooltip_text(Some(if open { tr("Hide Chat (F9)") } else { tr("Show Chat (F9)") }));
        let count = self.unread.get();
        let shown = !open && count > 0;
        self.chat_badge.set_visible(shown);
        self.chat_badge.set_label(&if count > 99 { "99+".to_string() } else { count.to_string() });
        // A screen reader hears the count with the button, as the badge is left out.
        let description = if shown { mini_call::unread_label(count) } else { String::new() };
        self.chat_button.update_property(&[gtk::accessible::Property::Description(&description)]);
    }

    /// Mutes or unmutes, as the microphone's button does (the top bar icon's menu, the global key).
    pub fn toggle_mute(&self) {
        self.mute_button.set_active(!self.mute_button.is_active());
    }

    pub fn is_muted(&self) -> bool {
        self.mute_button.is_active()
    }

    /// Binds the global mute key while the call runs, where the desktop has the GlobalShortcuts portal; without it,
    /// the call has its own keys only, and the log says why. The desktop's question for the key, cancelled once, is
    /// not asked at each call: the cancel is kept (`Settings::mute_key_declined`) until Preferences, Calls' Global
    /// Mute Key asks again.
    pub fn bind_mute_shortcut(self: &Rc<Self>) {
        if self.mute_shortcut.borrow().is_some() {
            return;
        }
        if self.parent.upgrade().is_some_and(|parent| parent.store.settings().mute_key_declined) {
            log::info!("no global mute key: its question was cancelled, and Preferences asks again");
            return;
        }
        let (pressed, presses) = async_channel::unbounded::<()>();
        // Translators: what the system's keyboard shortcut dialog says the app's global key does.
        let description = tr("Mute or unmute the call").to_string();
        tasks::run(
            async move {
                vox_linux::shortcuts::bind_mute(description, move || {
                    let _ = pressed.send_blocking(());
                })
                .await
            },
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |bound| match bound {
                    Ok(shortcut) if this.open.get() => {
                        *this.mute_shortcut.borrow_mut() = Some(shortcut);
                        glib::spawn_future_local(glib::clone!(
                            #[weak]
                            this,
                            async move {
                                while presses.recv().await.is_ok() {
                                    this.toggle_mute();
                                }
                            }
                        ));
                    }
                    Ok(_) => {}
                    Err(vox_linux::shortcuts::ShortcutError::Declined) => {
                        log::info!("no global mute key: its question was cancelled, kept until Preferences asks again");
                        if let Some(parent) = this.parent.upgrade() {
                            let mut settings = parent.store.settings();
                            settings.mute_key_declined = true;
                            let _ = parent.store.save_settings(&settings);
                        }
                    }
                    Err(error) => log::warn!("no global mute key: {error}"),
                }
            ),
        );
    }

    /// "You are muted" shows or goes (`MutedNotice`'s change): a toast over the stage's foot with Unmute, which stays
    /// until the speech has stopped a while, or the person closes it.
    fn show_muted_notice(self: &Rc<Self>, change: Option<bool>) {
        match change {
            Some(true) => {
                // Translators: a toast in a call when one speaks while muted.
                let toast = adw::Toast::builder().title(tr("You are muted")).button_label(tr("Unmute")).timeout(0).priority(adw::ToastPriority::High).build();
                toast.connect_button_clicked(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| this.mute_button.set_active(false)
                ));
                toast.connect_dismissed(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |toast| {
                        let ours = this.muted_toast.borrow().as_ref() == Some(toast);
                        if ours {
                            this.muted_toast.borrow_mut().take();
                        }
                        // Closed by the person (not by Unmute, which unmuted, nor by the window): not again for a while.
                        if ours && !this.hiding_toast.get() && this.mute_button.is_active() {
                            let _ = this.muted_notice.borrow_mut().dismissed(this.now_ms());
                        }
                    }
                ));
                self.toasts.add_toast(toast.clone());
                *self.muted_toast.borrow_mut() = Some(toast);
            }
            Some(false) => {
                let toast = self.muted_toast.borrow_mut().take();
                if let Some(toast) = toast {
                    self.hiding_toast.set(true);
                    toast.dismiss();
                    self.hiding_toast.set(false);
                }
            }
            None => {}
        }
    }

    /// Push to talk: Space held while the call's window has the focus unmutes, letting go mutes again; the window
    /// losing the focus counts as letting go. Space is taken before the focused widget sees it, so it never presses
    /// a focused button (Leave Call, say) by habit; Enter still does. Not in the sheet before joining or another
    /// dialog over the window, nor in a menu or a popover, and not at all when Preferences turn it off.
    fn push_to_talk_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let held_space = |key: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType| key == gtk::gdk::Key::space && !modifiers.intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK | gtk::gdk::ModifierType::SUPER_MASK | gtk::gdk::ModifierType::SHIFT_MASK);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, key, _, modifiers| {
                if !held_space(key, modifiers) {
                    return glib::Propagation::Proceed;
                }
                if this.push_to_talk.borrow().is_held() {
                    return glib::Propagation::Stop;
                }
                // Only for the window itself: a dialog over it, or a popover's own surface, keeps its Space, and so
                // does the chat panel with the focus in it (its message field, a message).
                let own_surface = controller.current_event().and_then(|event| event.surface()) == this.window.surface();
                let enabled = this.parent.upgrade().is_some_and(|parent| parent.store.settings().push_to_talk);
                if !enabled || !own_surface || this.window.visible_dialog().is_some() || this.call.borrow().is_none() || this.focus_in_chat() {
                    return glib::Propagation::Proceed;
                }
                if this.push_to_talk.borrow_mut().press(this.mute_button.is_active()) {
                    this.mute_button.set_active(false);
                }
                glib::Propagation::Stop
            }
        ));
        keys.connect_key_released(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::space {
                    this.end_push_to_talk();
                }
            }
        ));
        self.window.add_controller(keys);
        self.window.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |window| {
                if !window.is_active() {
                    this.end_push_to_talk();
                }
            }
        ));
    }

    /// Space let go, or the window lost the focus: muted again, if push to talk unmuted it.
    fn end_push_to_talk(&self) {
        if self.push_to_talk.borrow_mut().release() {
            self.mute_button.set_active(true);
        }
    }

    /// Each tile's raised hand and its number in the order raised; with `changed`, the conversation's people list
    /// follows.
    fn show_hands(&self, changed: bool) {
        let hands = self.hands.borrow();
        let show = |tile: &Tile| match hands.position(&tile.key) {
            Some((position, count)) => {
                tile.hand.set_visible(true);
                tile.hand.set_tooltip_text(Some(&call_basics::hand_tooltip(position, count)));
                tile.hand_number.set_label(&position.to_string());
                tile.hand_number.set_tooltip_text(Some(&call_basics::hand_tooltip(position, count)));
                tile.hand_number.set_visible(true);
            }
            None => {
                tile.hand.set_visible(false);
                tile.hand_number.set_visible(false);
            }
        };
        show(&self.own_tile);
        for tile in self.tiles.borrow().values() {
            show(tile);
        }
        drop(hands);
        self.show_compact_state();
        if let (true, Some(parent)) = (changed, self.parent.upgrade()) {
            parent.call_hands_changed(&self.token);
        }
    }

    /// Others' hands raised, said in a short toast over the stage; hands raised close together grow the toast that
    /// shows rather than queue toasts of their own (`HandToast`).
    fn say_hands(self: &Rc<Self>, words: &str) {
        if let Some(toast) = self.hand_toast_shown.borrow().as_ref() {
            toast.set_title(words);
            return;
        }
        let toast = adw::Toast::builder().title(words).timeout(4).build();
        toast.connect_dismissed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |toast| {
                if this.hand_toast_shown.borrow().as_ref() == Some(toast) {
                    this.hand_toast_shown.borrow_mut().take();
                }
            }
        ));
        self.toasts.add_toast(toast.clone());
        *self.hand_toast_shown.borrow_mut() = Some(toast);
    }

    /// The raised hands by Talk session (one's own by the call's own), each with its place and how many are up.
    pub fn hand_positions(&self) -> HashMap<String, (usize, usize)> {
        let hands = self.hands.borrow();
        let own = self.own_session.borrow().clone();
        hands
            .order()
            .into_iter()
            .filter_map(|key| {
                let session = if key == OWN { own.clone() } else { key.to_string() };
                Some((session, hands.position(key)?)).filter(|(session, _)| !session.is_empty())
            })
            .collect()
    }

    fn on_event(self: &Rc<Self>, event: CallEvent) {
        match event {
            CallEvent::Joined { session_id, .. } => {
                *self.own_session.borrow_mut() = session_id;
                // Hands up before this join (or this reconnection) are not said.
                *self.hand_toast.borrow_mut() = HandToast::new(epoch_ms());
                self.status.set_label("");
                self.show_progress();
                self.bind_mute_shortcut();
                self.show_compact_state();
            }
            CallEvent::Reconnecting => {
                self.reconnecting.set(true);
                self.status.set_label(tr("Reconnecting…"));
                self.title.set_subtitle(tr("Reconnecting"));
                self.show_compact_state();
            }
            CallEvent::Reconnected { .. } => {
                self.reconnecting.set(false);
                self.status.set_label("");
                self.show_progress();
                self.show_compact_state();
            }
            CallEvent::Recording { status } => {
                let now = Recording::from_status(status);
                let before = self.recording_state.replace(now);
                self.recording.set_visible(now != Recording::Off);
                self.show_compact_state();
                if now != Recording::Off {
                    // A dot while it records or is about to; a warning once it failed, which records nothing.
                    self.recording_icon.set_icon_name(Some(if now == Recording::Failed { "dialog-warning-symbolic" } else { "media-record-symbolic" }));
                    self.recording_text.set_label(now.label());
                    self.recording.set_tooltip_text(Some(now.tooltip()));
                }
                // Being recorded is a privacy matter: a screen reader hears each change, wherever the focus is.
                if let Some(said) = Recording::announcement(before, now) {
                    self.window.upcast_ref::<gtk::Widget>().announce(said, gtk::AccessibleAnnouncementPriority::High);
                }
            }
            CallEvent::LiveTranscription(on) => {
                if self.transcription_button.is_active() != on {
                    self.transcription_button.set_active(on);
                }
            }
            CallEvent::Transcript { speaker, text, .. } => {
                if self.transcription_button.is_active() {
                    let tiles = self.tiles.borrow();
                    let name = tiles.get(&speaker).map(|tile| tile.name.label().to_string());
                    let own = name.is_none() && *self.own_session.borrow() == speaker;
                    self.caption.set_label(&call_basics::caption(name.as_deref(), own, &text));
                    self.caption.set_visible(true);
                }
            }
            CallEvent::Participants(participants) => self.update_tiles(participants),
            CallEvent::Connected(_) => {
                self.status.set_label("");
                if self.connected_at.get().is_none() {
                    self.connected_at.set(Some(std::time::Instant::now()));
                    self.show_compact_state();
                }
            }
            CallEvent::Speaking(speaking) => self.spoke(&self.own_tile, speaking),
            CallEvent::SpeakingWhileMuted(heard) => {
                let change = self.muted_notice.borrow_mut().speech(heard, self.now_ms());
                self.show_muted_notice(change);
            }
            CallEvent::RemoteSpeaking { session_id, speaking } => {
                let changed = match self.tiles.borrow().get(&session_id) {
                    Some(tile) if tile.speaking.get() != speaking => {
                        self.spoke(tile, speaking);
                        true
                    }
                    _ => false,
                };
                // Who speaks is the speaker view's stage, and comes onto the grid's first page.
                if changed {
                    self.arrange();
                }
            }
            CallEvent::Reaction { from, emoji } => {
                // Translators: a participant whose name is not known yet, in a call.
                let name = self.tiles.borrow().get(&from).map(|tile| tile.name.label().to_string()).unwrap_or_else(|| tr("Someone").to_string());
                self.float_reaction(&emoji, &name);
            }
            CallEvent::ForceMuted => {
                self.status.set_label(tr("A moderator muted you"));
                // The button shows it; unmuting stays the person's choice.
                self.mute_button.set_active(true);
            }
            CallEvent::VideoFrame { key, frame } => self.show_frame(&key, frame),
            // A screen share that stopped takes its tile with it.
            CallEvent::Closed(key) if key.room_type == "screen" => {
                let tile_key = format!("screen:{}", key.session);
                let removed = self.tiles.borrow_mut().remove(&tile_key);
                if let Some(tile) = removed {
                    self.forget_tile(&tile);
                    self.arrange();
                }
            }
            CallEvent::VideoCodecs(plan) => {
                let names = |codecs: &[vox_call::codecs::VideoCodec]| codecs.iter().map(|codec| codec.name()).collect::<Vec<_>>().join(", ");
                let line = format!("offered: sending {}; receiving {}; through the HPB {}", names(&plan.send), names(&plan.receive), names(&plan.publish));
                self.log_once(format!("video: {line}"));
                note_call_video(" offered".into(), line);
            }
            CallEvent::VideoStream { key, sending, codec, coder, hardware } => {
                let rung = if hardware { "hardware" } else { "software" };
                let line = if sending {
                    format!("sending {codec} to {} ({}), encoded by {coder} ({rung})", key.session, key.room_type)
                } else {
                    format!("receiving {codec} from {} ({}), decoded by {coder} ({rung})", key.session, key.room_type)
                };
                self.log_once(format!("video: {line}"));
                note_call_video(format!("{} {} {}", key.session, key.room_type, if sending { "sending" } else { "receiving" }), line);
            }
            CallEvent::SwitchTo { token } => {
                if let Some(window) = self.parent.upgrade() {
                    crate::breakout_rooms::switch_call(&window, &self.token, &token);
                }
            }
            // This client's own leave ends it as "left": the window is gone already.
            CallEvent::Ended { reason } if reason == "left" => {}
            CallEvent::Ended { reason } => {
                let ender = self.parent.upgrade().and_then(|parent| parent.call_ender(&self.token));
                if let Some(parent) = self.parent.upgrade() {
                    parent.call_ended(self.generation);
                }
                self.ended(&ended_label(&reason), Ending::from_reason(&reason, ender));
            }
            CallEvent::Warning(warning) => log::warn!("call: {warning}"),
            _ => {}
        }
    }

    /// The call ended without this client leaving: the window says why for a moment (the Compact View in its line,
    /// "Call ended" or who ended it), then goes, and with it the call's media and objects, which leave the
    /// conversation's session.
    pub fn ended(self: &Rc<Self>, why: &str, ending: Ending) {
        // A breakout room's lobby ends its call as the rooms close (the signaling's end, or the list's without it):
        // the call may still go back to the parent, with the camera as it was.
        if let Some(parent) = self.parent.upgrade() {
            crate::breakout_rooms::call_ended(&parent, &self.token, self.camera_on());
        }
        self.status.set_label(why);
        // Translators: the subtitle of a call's window after the call ended.
        self.title.set_subtitle(tr("Ended"));
        self.running.store(false, Ordering::Relaxed);
        *self.ending.borrow_mut() = Some(ending);
        self.mute_shortcut.borrow_mut().take();
        self.show_compact_state();
        // Nothing to control any more: only the line shows, until the window goes.
        self.compact.call_over();
        let shown = std::time::Duration::from_millis(mini_call::ENDED_SHOWN_MS);
        glib::timeout_add_local_once(shown, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || this.close_window()
        ));
    }

    /// The milliseconds of the speaking times' clock.
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// A tile's speaking changed: its ring, and when it last started.
    fn spoke(&self, tile: &Tile, speaking: bool) {
        if speaking {
            tile.frame.add_css_class("speaking");
            if !tile.speaking.get() {
                tile.last_spoke.set(Some(self.now_ms()));
            }
        } else {
            tile.frame.remove_css_class("speaking");
        }
        tile.speaking.set(speaking);
    }

    /// The tiles as the layout takes them: one's own, then the others and the shares in the order they came.
    fn layout_tiles(&self) -> Vec<call_layout::Tile> {
        let describe = |tile: &Tile, kind: TileKind, camera_on: bool| call_layout::Tile {
            key: tile.key.clone(),
            kind,
            camera_on,
            speaking: tile.speaking.get(),
            last_spoke_ms: tile.last_spoke.get(),
        };
        let tiles = self.tiles.borrow();
        std::iter::once(describe(&self.own_tile, TileKind::Own, self.camera_on.load(Ordering::Relaxed)))
            .chain(self.order.borrow().iter().filter_map(|key| {
                let tile = tiles.get(key)?;
                Some(match key.starts_with("screen:") {
                    true => describe(tile, TileKind::Screen, true),
                    false => describe(tile, TileKind::Person, tile.camera_on.get()),
                })
            }))
            .collect()
    }

    /// The tile of a key, one's own included.
    fn with_tile<T>(&self, key: &str, act: impl FnOnce(&Tile) -> T) -> Option<T> {
        if key == OWN {
            return Some(act(&self.own_tile));
        }
        self.tiles.borrow().get(key).map(act)
    }

    /// Where the tiles go (`vox_core::call_layout`). Nobody else yet: the conversation's picture fills the stage and
    /// one's own tile is in its corner. One other: their tile fills the stage and one's own is small in the corner,
    /// as video calls show it. More: a page of the grid, or one tile on the stage and the others in the strip. A tile
    /// already in its place stays, so its picture never blinks; a tile not shown is taken out, and through the HPB
    /// asks for no video.
    fn arrange(&self) {
        let tiles = self.layout_tiles();
        let (width, height) = self.stage_size.get();
        let arrangement = self.layout.borrow_mut().arrange(&tiles, self.now_ms(), width, height, self.narrow.get());
        // Each tile shown: where, and its avatar's size.
        let grid_avatar = |count: usize| match count {
            0..=4 => 96,
            5..=9 => 64,
            _ => 48,
        };
        let mut placed: Vec<(&str, Place, i32)> = Vec::new();
        let cells = arrangement.grid_cells();
        match &arrangement {
            Arrangement::Waiting { own } => placed.extend(own.iter().map(|own| (own.as_str(), Place::Corner, 48))),
            Arrangement::Solo { other, own } => {
                placed.push((other, Place::Grid, 96));
                placed.extend(own.iter().map(|own| (own.as_str(), Place::Corner, 48)));
            }
            Arrangement::Grid { tiles, .. } => placed.extend(tiles.iter().map(|key| (key.as_str(), Place::Grid, grid_avatar(cells)))),
            Arrangement::Stage { stage, strip, .. } => {
                placed.push((stage, Place::Main, 96));
                placed.extend(strip.iter().map(|key| (key.as_str(), Place::Strip, 48)));
            }
        }
        // What is not shown goes first, so the grid's positions count only what is, and the empty cells with it.
        for tile in tiles.iter().filter(|tile| !placed.iter().any(|(key, ..)| *key == tile.key)) {
            self.with_tile(&tile.key, |tile| self.detach(&tile.frame));
        }
        for filler in self.grid_fillers.take() {
            self.grid.remove(&filler);
        }
        let mut in_grid = 0;
        let mut previous_in_strip: Option<gtk::Widget> = None;
        for (key, place, avatar) in &placed {
            self.with_tile(key, |tile| {
                self.place(&tile.frame, *place, in_grid);
                tile.avatar.set_size(*avatar);
                // On the stage a picture is shown whole, whatever its shape; a tile elsewhere is filled. A shared
                // screen is always shown whole.
                let whole = *place == Place::Main || tile.key.starts_with("screen:");
                tile.picture.set_content_fit(if whole { gtk::ContentFit::Contain } else { gtk::ContentFit::Cover });
                // The strip in the layout's order.
                if *place == Place::Strip {
                    self.strip.reorder_child_after(&tile.frame, previous_in_strip.as_ref());
                    previous_in_strip = Some(tile.frame.clone().upcast());
                }
            });
            if *place == Place::Grid {
                in_grid += 1;
            }
        }
        // A later page that is not full keeps the first page's cells: the rest of them stay empty.
        if let Arrangement::Grid { tiles, .. } = &arrangement {
            let mut fillers = self.grid_fillers.borrow_mut();
            for _ in tiles.len()..cells {
                let filler = gtk::FlowBoxChild::builder().can_focus(false).can_target(false).build();
                self.grid.append(&filler);
                fillers.push(filler);
            }
        }
        let own = &self.own_tile.frame;
        let cornered = matches!(arrangement, Arrangement::Waiting { own: Some(_) } | Arrangement::Solo { own: Some(_), .. });
        if cornered {
            own.add_css_class("call-corner-tile");
        } else {
            own.remove_css_class("call-corner-tile");
        }
        self.corner.set_visible(cornered);
        // Pinned tiles say so.
        let pinned = self.layout.borrow().pinned().map(str::to_string);
        for tile in self.tiles.borrow().values() {
            tile.pin.set_visible(pinned.as_deref() == Some(tile.key.as_str()));
        }
        self.stage.set_visible_child_name(match &arrangement {
            Arrangement::Waiting { .. } => "waiting",
            Arrangement::Stage { .. } => "stage",
            Arrangement::Grid { tiles, .. } if tiles.is_empty() => "hidden",
            _ => "grid",
        });
        let across = match &arrangement {
            Arrangement::Grid { across, .. } => *across,
            _ => 1,
        };
        self.grid.set_min_children_per_line(across);
        self.grid.set_max_children_per_line(across);
        // The strip at the side: a column that scrolls down; below: a row that scrolls across.
        self.strip_side.set(None);
        if let Arrangement::Stage { side, .. } = &arrangement {
            self.strip_side.set(Some(*side));
            let at_side = *side == StripSide::Side;
            self.stage_box.set_orientation(if at_side { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical });
            self.strip.set_orientation(if at_side { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal });
            self.strip_scroller.set_policy(if at_side { gtk::PolicyType::Never } else { gtk::PolicyType::Automatic }, if at_side { gtk::PolicyType::Automatic } else { gtk::PolicyType::Never });
            self.strip_scroller.set_propagate_natural_width(at_side);
            self.strip_scroller.set_propagate_natural_height(!at_side);
        }
        // The grid's pages.
        let (page, pages) = match &arrangement {
            Arrangement::Grid { page, pages, .. } => (*page, *pages),
            _ => (0, 1),
        };
        self.pages.set(pages);
        self.pager.set_visible(pages > 1);
        self.follow_video();
        self.page_label.set_label(&fill(tr("{position} of {count}"), &[("position", &(page + 1)), ("count", &pages)]));
        self.page_previous.set_sensitive(page > 0);
        self.page_next.set_sensitive(page + 1 < pages);
        // The switch shows while there is a choice (none in the small window while sharing).
        let compact = self.layout.borrow().compact;
        self.layout_switch.set_visible(!compact && tiles.iter().filter(|tile| tile.kind == TileKind::Person).count() >= 2);
        self.ask_layers(&arrangement);
        *self.arranged.borrow_mut() = Some(arrangement);
        self.lift_soon();
    }

    /// Through the HPB, each of the others' tiles asks for the video layer it needs now, when that changed.
    fn ask_layers(&self, arrangement: &Arrangement) {
        let Some(call) = self.call.borrow().clone() else { return };
        let layout = self.layout.borrow();
        let mut layers = self.layers.borrow_mut();
        for key in self.tiles.borrow().keys() {
            let layer = layout.layer(arrangement, key);
            if layers.get(key) == Some(&layer) {
                continue;
            }
            layers.insert(key.clone(), layer);
            let peer = match key.strip_prefix("screen:") {
                Some(session) => PeerKey::screen(session),
                None => PeerKey::video(key),
            };
            call.receive(peer, match layer.simulcast() {
                Some((substream, temporal)) => Receive::Layer { substream, temporal },
                None => Receive::Paused,
            });
        }
    }

    /// A tile that went (its participant left, or the share ended): out of the stage, its share's window closed.
    fn forget_tile(&self, tile: &Tile) {
        self.detach(&tile.frame);
        self.order.borrow_mut().retain(|key| *key != tile.key);
        self.last_frame.borrow_mut().remove(&tile.key);
        self.layers.borrow_mut().remove(&tile.key);
        let window = self.share_windows.borrow_mut().remove(&tile.key);
        if let Some(window) = window {
            window.close();
        }
    }

    /// A tile's click and its menu: a click puts it on the stage and takes it back; a right click or a long press
    /// opens its menu, built for its state each time.
    fn wire_tile(self: &Rc<Self>, tile: &Tile) {
        let key = tile.key.clone();
        tile.menu.set_create_popup_func(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            key,
            move |button| button.set_menu_model(Some(&this.tile_menu(&key)))
        ));
        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = menu)]
            tile.menu,
            move |gesture, _, _, _| {
                if gesture.current_button() == gtk::gdk::BUTTON_SECONDARY {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    menu.popup();
                }
            }
        ));
        click.connect_released(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            key,
            move |gesture, presses, _, _| {
                if gesture.current_button() == gtk::gdk::BUTTON_PRIMARY && presses == 1 {
                    this.clicked(&key);
                }
            }
        ));
        tile.frame.add_controller(click);
        let press = gtk::GestureLongPress::builder().touch_only(true).build();
        press.connect_pressed(glib::clone!(
            #[weak(rename_to = menu)]
            tile.menu,
            move |_, _, _| menu.popup()
        ));
        tile.frame.add_controller(press);
    }

    /// A tile clicked: onto the stage, or back from it. One's own tile in its corner is dragged, not clicked.
    fn clicked(&self, key: &str) {
        // The Compact View's one tile is the core's choice; a click there is the start of a drag or a double click.
        if self.compact_on.get() {
            return;
        }
        let cornered = matches!(&*self.arranged.borrow(), Some(Arrangement::Waiting { .. }) | Some(Arrangement::Solo { own: Some(_), .. }));
        if key == OWN && cornered {
            return;
        }
        self.layout.borrow_mut().click(key);
        self.arrange();
    }

    /// A tile's menu for its state now: what it offers is the core's (`LayoutState::tile_menu`).
    fn tile_menu(&self, key: &str) -> gio::Menu {
        let layout = self.layout.borrow();
        let menu = gio::Menu::new();
        let target = key.to_variant();
        let kind = if key == OWN {
            TileKind::Own
        } else if key.starts_with("screen:") {
            TileKind::Screen
        } else {
            TileKind::Person
        };
        let Some(arranged) = self.arranged.borrow().clone() else { return menu };
        for action in layout.tile_menu(&arranged, key, kind) {
            let name = match action {
                TileAction::PutOnStage | TileAction::BackToLayout => "call.stage",
                TileAction::HideMyVideo => "call.hide-own",
                TileAction::OpenInNewWindow => "call.pop-out",
                TileAction::PinForMe | TileAction::Unpin => "call.pin",
            };
            if action == TileAction::HideMyVideo {
                menu.append(Some(action.label()), Some(name));
            } else {
                menu.append_item(&crate::menus::item(action.label(), name, Some(&target)));
            }
        }
        menu
    }

    /// A share in a window of its own, out of the call's stage until that window closes.
    fn pop_out(self: &Rc<Self>, key: &str) {
        if let Some(window) = self.share_windows.borrow().get(key) {
            window.present();
            return;
        }
        let Some((title, paintable)) = self.tiles.borrow().get(key).map(|tile| (tile.name.label().to_string(), tile.picture.paintable())) else { return };
        let weak = Rc::downgrade(self);
        let closed = key.to_string();
        let window = crate::share_window::ShareWindow::open(&self.window, &title, move || {
            let Some(this) = weak.upgrade() else { return };
            this.share_windows.borrow_mut().remove(&closed);
            this.layout.borrow_mut().pop_out(&closed, false);
            this.arrange();
        });
        if let Some(paintable) = paintable {
            window.show(&paintable);
        }
        self.share_windows.borrow_mut().insert(key.to_string(), window);
        self.layout.borrow_mut().pop_out(key, true);
        self.arrange();
    }

    /// The person chose the grid or the speaker view: it holds, and is kept for the conversation's next call.
    fn choose_layout(&self, choice: LayoutChoice) {
        self.layout.borrow_mut().choice = choice;
        self.remember_layout();
        self.arrange();
    }

    /// The header's switch on the chosen layout, without that counting as a choice.
    fn show_choice(&self) {
        self.following_layout.set(true);
        self.layout_switch.set_active_name(Some(self.layout.borrow().choice.key()));
        self.following_layout.set(false);
    }

    /// Keeps the conversation's layout for its next call.
    fn remember_layout(&self) {
        if let Some(parent) = self.parent.upgrade() {
            let _ = parent.store.save_call_layout(&self.account_key, &self.token, &self.layout.borrow().remembered());
        }
    }

    /// The grid's next or previous page.
    fn turn_page(&self, forward: bool) {
        if self.layout.borrow_mut().turn_page(forward, self.pages.get()) {
            self.arrange();
        }
    }

    /// The stage was resized: the strip moves when the other side leaves the stage the larger (once the resize is
    /// laid out, as nothing may move while it is).
    fn stage_resized(self: &Rc<Self>, width: f64, height: f64) {
        self.stage_size.set((width, height));
        self.lift_soon();
        let Some(side) = self.strip_side.get() else { return };
        if call_layout::strip_side(self.layout.borrow().strip, width, height) != side {
            self.strip_side.set(None);
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move || this.arrange()
            ));
        }
    }

    /// Puts a tile's frame in its place, unless it is there already, sized for it; in the grid at `position`.
    fn place(&self, frame: &gtk::Box, place: Place, position: usize) {
        let parent = frame.parent();
        let there = match place {
            Place::Grid => parent.as_ref().and_then(|parent| parent.downcast_ref::<gtk::FlowBoxChild>().map(|cell| cell.index())).is_some_and(|index| usize::try_from(index).ok() == Some(position)),
            Place::Main => parent.as_ref() == Some(self.stage_main.upcast_ref()),
            Place::Strip => parent.as_ref() == Some(self.strip.upcast_ref()),
            Place::Corner => parent.as_ref() == Some(self.corner.upcast_ref()),
        };
        if there {
            return;
        }
        self.detach(frame);
        // In the strip a tile keeps a small fixed size; elsewhere it fills what it is given (the grid's down to a
        // size four fit across a small window).
        let small = place == Place::Strip;
        frame.set_hexpand(!small);
        frame.set_vexpand(!small);
        match place {
            Place::Grid => frame.set_size_request(120, 68),
            _ => frame.set_size_request(160, 90),
        }
        match place {
            Place::Grid => self.grid.insert(frame, i32::try_from(position).unwrap_or(-1)),
            Place::Main => self.stage_main.append(frame),
            Place::Strip => self.strip.append(frame),
            Place::Corner => self.corner.append(frame),
        }
    }

    /// Takes a tile's frame out of wherever it is (a grid's cell goes with it).
    fn detach(&self, frame: &gtk::Box) {
        let Some(parent) = frame.parent() else { return };
        if let Some(cell) = parent.downcast_ref::<gtk::FlowBoxChild>() {
            cell.set_child(None::<&gtk::Widget>);
            self.grid.remove(cell);
        } else if let Some(container) = parent.downcast_ref::<gtk::Box>() {
            container.remove(frame);
        }
    }

    /// The corner tile's size: its height by the window's width, its width by the camera's shape.
    fn size_corner(&self) {
        let height = self.corner_height.get();
        let width = (f64::from(height) * self.own_aspect.get().clamp(0.5, 2.5)).round() as i32;
        self.corner.set_size_request(width, height);
    }

    /// One's own corner tile can be dragged to another corner of the stage: it follows the pointer, and settles in the
    /// corner nearest to where it is let go.
    fn drag_corner(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        let start = Rc::new(std::cell::Cell::new((0.0, 0.0)));
        self.corner.set_cursor_from_name(Some("grab"));
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            start,
            move |_, _, _| {
                if let Some(bounds) = this.corner.compute_bounds(&this.stage_overlay) {
                    start.set((f64::from(bounds.x()), f64::from(bounds.y())));
                }
                this.corner.set_cursor_from_name(Some("grabbing"));
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            start,
            move |_, dx, dy| {
                let (x, y) = this.corner_position(start.get(), dx, dy);
                this.anchor_corner(gtk::Align::Start, gtk::Align::Start, x, y);
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            start,
            move |_, dx, dy| {
                let (x, y) = this.corner_position(start.get(), dx, dy);
                let (stage_width, stage_height) = (f64::from(this.stage_overlay.width()), f64::from(this.stage_overlay.height()));
                let (width, height) = (f64::from(this.corner.width()), f64::from(this.corner.height()));
                let right = x + width / 2.0 > stage_width / 2.0;
                let bottom = y + height / 2.0 > stage_height / 2.0;
                let horizontal = if right { gtk::Align::End } else { gtk::Align::Start };
                let vertical = if bottom { gtk::Align::End } else { gtk::Align::Start };
                this.anchor_corner(horizontal, vertical, CORNER_MARGIN_X, CORNER_MARGIN_Y);
                this.corner.set_cursor_from_name(Some("grab"));
            }
        ));
        self.corner.add_controller(drag);
    }

    /// Where the dragged corner tile is, kept inside the stage.
    fn corner_position(&self, start: (f64, f64), dx: f64, dy: f64) -> (f64, f64) {
        let room_x = f64::from((self.stage_overlay.width() - self.corner.width()).max(0));
        let room_y = f64::from((self.stage_overlay.height() - self.corner.height()).max(0));
        ((start.0 + dx).clamp(0.0, room_x), (start.1 + dy).clamp(0.0, room_y))
    }

    /// Anchors the corner tile to a side of the stage at a distance from it (from the start or the end).
    fn anchor_corner(&self, horizontal: gtk::Align, vertical: gtk::Align, x: f64, y: f64) {
        let corner = &self.corner;
        corner.set_halign(horizontal);
        corner.set_valign(vertical);
        let (x, y) = (x.round() as i32, y.round() as i32);
        let start = horizontal == gtk::Align::Start;
        corner.set_margin_start(if start { x } else { 0 });
        corner.set_margin_end(if start { 0 } else { x });
        let top = vertical == gtk::Align::Start;
        corner.set_margin_top(if top { y } else { 0 });
        self.corner_bottom.set(if top { 0 } else { y });
        self.lift_over_controls();
    }

    /// A reaction floats up over the stage from its lower left, with who sent it, and fades: a few seconds of
    /// animation for each, and none while there is none (with animations off, it shows still for as long).
    fn float_reaction(&self, emoji: &str, name: &str) {
        let layer = &self.reactions_layer;
        let (width, height) = (f64::from(layer.width()), f64::from(layer.height()));
        self.floating.borrow_mut().retain(|animation| animation.state() != adw::AnimationState::Finished);
        if width < 1.0 || height < 1.0 || self.floating.borrow().len() >= call_basics::REACTIONS_AT_ONCE {
            return;
        }
        let bubble = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).build();
        bubble.append(&gtk::Label::builder().label(emoji).css_classes(["call-reaction"]).build());
        // A GtkFixed gives its children their smallest size, so the name asks for its own width.
        let chars = i32::try_from(name.chars().count().min(16)).unwrap_or(16);
        bubble.append(
            &gtk::Label::builder()
                .label(name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .width_chars(chars)
                .max_width_chars(16)
                .css_classes(["osd", "call-reaction-name"])
                .build(),
        );
        // Spread across the stage's lower left, so several at once do not cover each other.
        let sent = self.reactions_sent.get();
        self.reactions_sent.set(sent.wrapping_add(1));
        let x = 24.0 + f64::from(sent.wrapping_mul(53) % 160).min((width - 120.0).max(0.0));
        let (_, natural, _, _) = bubble.measure(gtk::Orientation::Vertical, -1);
        // Over the call, not over the strip of people under the stage.
        let strip_below = match self.strip_side.get() {
            Some(StripSide::Below) => f64::from(self.strip_scroller.height()),
            _ => 0.0,
        };
        let bottom = (height - strip_below - f64::from(natural) - 72.0).max(0.0);
        layer.put(&bubble, x, bottom);
        let remove = glib::clone!(
            #[weak]
            layer,
            #[weak]
            bubble,
            move || layer.remove(&bubble)
        );
        if !adw::is_animations_enabled(&bubble) {
            glib::timeout_add_seconds_local_once(3, remove);
            return;
        }
        let rise = (height * 0.6).min(bottom);
        let target = adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak]
            layer,
            #[weak]
            bubble,
            move |value| {
                layer.move_(&bubble, x, bottom - rise * value);
                bubble.set_opacity(if value < 0.7 { 1.0 } else { (1.0 - value) / 0.3 });
            }
        ));
        let animation = adw::TimedAnimation::builder().widget(&bubble).value_from(0.0).value_to(1.0).duration(4000).easing(adw::Easing::EaseOutSine).target(&target).build();
        // Kept until it is done (and dropped with the next reaction, or the window).
        animation.connect_done(move |_| remove());
        self.floating.borrow_mut().push(animation.clone());
        animation.play();
    }

    /// A participant's name: the server's display name (never the login), else the name they told, else their user
    /// id until the names come.
    fn display_name(&self, participant: &Participant) -> String {
        let names = self.names.borrow();
        names
            .get(&format!("s:{}", participant.session_id))
            .or_else(|| names.get(&format!("u:{}", participant.user_id)).filter(|_| !participant.user_id.is_empty()))
            .cloned()
            .or_else(|| participant.state.nick.clone().filter(|nick| !nick.is_empty()))
            .unwrap_or_else(|| if participant.user_id.is_empty() { tr("Guest").to_string() } else { participant.user_id.clone() })
    }

    /// Asks the conversation's participants for the names of those in the call, at most every few seconds, when
    /// someone in the call is not named yet.
    fn ask_names(self: &Rc<Self>, participants: &[Participant]) {
        let unknown = {
            let names = self.names.borrow();
            participants.iter().any(|participant| !names.contains_key(&format!("s:{}", participant.session_id)) && !names.contains_key(&format!("u:{}", participant.user_id)))
        };
        if !unknown || self.names_asked.get().is_some_and(|asked| asked.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.names_asked.set(Some(std::time::Instant::now()));
        let (client, token) = (self.session_client.clone(), self.token.clone());
        tasks::run(async move { client.participants(&token, false).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let Ok(participants) = result else { return };
                {
                    let mut names = this.names.borrow_mut();
                    for participant in participants.iter().filter(|participant| !participant.display_name.is_empty()) {
                        for session in &participant.session_ids {
                            names.insert(format!("s:{session}"), participant.display_name.clone());
                        }
                        if participant.actor_type == "users" {
                            names.insert(format!("u:{}", participant.actor_id), participant.display_name.clone());
                        }
                    }
                }
                this.rename_tiles();
            }
        ));
    }

    /// The tiles' names again, once the participants' names came.
    fn rename_tiles(&self) {
        let names = self.names.borrow();
        for (key, tile) in self.tiles.borrow().iter() {
            let (session, screen) = match key.strip_prefix("screen:") {
                Some(session) => (session, true),
                None => (key.as_str(), false),
            };
            let user = tile.user.borrow().clone();
            let Some(name) = names.get(&format!("s:{session}")).or_else(|| names.get(&format!("u:{user}")).filter(|_| !user.is_empty())) else { continue };
            // Translators: the name on the tile of a screen someone shares in a call: {name} is theirs.
            tile.name.set_label(&if screen { vox_core::mini_call::screen_name(name) } else { name.clone() });
            tile.avatar.set_text(Some(name));
        }
    }

    fn update_tiles(self: &Rc<Self>, participants: Vec<Participant>) {
        self.ask_names(&participants);
        // The hands in the order raised: by when each went up, as told, else as seen; one's own is kept here.
        let raised = participants.iter().filter(|participant| participant.state.hand_raised).map(|participant| (participant.session_id.as_str(), participant.state.hand_raised_at));
        let hands_changed = self.hands.borrow_mut().sync(raised, |key| key == OWN, epoch_ms());
        let own_session = self.own_session.borrow().clone();
        let names: Vec<(String, String, Option<i64>)> = participants
            .iter()
            .filter(|participant| participant.state.hand_raised && participant.session_id != own_session)
            .map(|participant| (participant.session_id.clone(), self.display_name(participant), participant.state.hand_raised_at))
            .collect();
        let others: Vec<(&str, &str, Option<i64>)> = names.iter().map(|(key, name, at)| (key.as_str(), name.as_str(), *at)).collect();
        let said = self.hand_toast.borrow_mut().update(&others, epoch_ms());
        if let Some(words) = said {
            self.say_hands(&words);
        } else if self.hand_toast.borrow().all_lowered() {
            // Every hand it names is down: a toast still queued behind another would say so late, and one showing
            // says what is no longer so.
            let moot = self.hand_toast_shown.borrow_mut().take();
            if let Some(toast) = moot {
                toast.dismiss();
            }
        }
        let mut tiles = self.tiles.borrow_mut();
        let present: Vec<String> = participants.iter().map(|participant| participant.session_id.clone()).collect();
        let gone: Vec<String> = tiles.keys().filter(|key| !present.contains(&key.trim_start_matches("screen:").to_string())).cloned().collect();
        for key in gone {
            if let Some(tile) = tiles.remove(&key) {
                self.forget_tile(&tile);
            }
        }
        for participant in participants {
            let name = self.display_name(&participant);
            let tile = tiles.entry(participant.session_id.clone()).or_insert_with(|| {
                // Placed by `arrange`, below.
                self.order.borrow_mut().push(participant.session_id.clone());
                let tile = tile(&participant.session_id, &name, 96);
                self.wire_tile(&tile);
                tile
            });
            tile.name.set_label(&name);
            tile.avatar.set_text(Some(&name));
            self.load_avatar(tile, &participant.user_id);
            tile.muted.set_visible(!participant.microphone_on());
            tile.camera_on.set(participant.camera_on());
            if !participant.camera_on() {
                tile.picture.set_visible(false);
                tile.avatar.set_visible(true);
            }
            // Muted, they do not speak, whatever the last word was.
            if !participant.microphone_on() {
                tile.frame.remove_css_class("speaking");
                tile.speaking.set(false);
            }
        }
        drop(tiles);
        // New tiles show their hands too, so this runs whenever the participants change.
        self.show_hands(hands_changed);
        self.arrange();
        self.show_progress();
    }

    /// The subtitle before the call's length counts (from the first connection): in the call, and alone in it or
    /// connecting to the others. One state, said once: the status line stays for what happens in the call.
    fn show_progress(&self) {
        if self.connected_at.get().is_some() || self.own_session.borrow().is_empty() {
            return;
        }
        self.title.set_subtitle(if self.tiles.borrow().is_empty() { tr("Waiting for Others") } else { tr("Connecting") });
    }

    /// Logs a line at info level (`G_MESSAGES_DEBUG=vox-nubis`), once per call.
    fn log_once(&self, line: String) {
        if self.logged.borrow_mut().insert(line.clone()) {
            glib::g_info!("vox-nubis", "{line}");
        }
    }

    fn show_frame(self: &Rc<Self>, key: &PeerKey, frame: vox_call::video::Picture) {
        // At most 20 pictures a second per tile: each picture drawn costs a frame of the window's, and on the
        // CPU rung a conversion, for little the eye gains past that.
        // A screen share gets a tile of its own, beside the person's, and its own pace.
        let tile_key = if key.room_type == "screen" { format!("screen:{}", key.session) } else { key.session.clone() };
        let now = std::time::Instant::now();
        let due = self.last_frame.borrow().get(&tile_key).is_none_or(|last| now.duration_since(*last) >= Duration::from_millis(50));
        if !due {
            return;
        }
        self.last_frame.borrow_mut().insert(tile_key.clone(), now);
        if key.room_type == "screen" && !self.tiles.borrow().contains_key(&tile_key) {
            let owner = self.tiles.borrow().get(&key.session).map(|tile| tile.name.label().to_string()).unwrap_or_default();
            let screen = tile(&tile_key, &vox_core::mini_call::screen_name(&owner), 96);
            self.wire_tile(&screen);
            // A screen is read, not filled: all of it shows.
            screen.picture.set_content_fit(gtk::ContentFit::Contain);
            self.tiles.borrow_mut().insert(tile_key.clone(), screen);
            self.order.borrow_mut().push(tile_key.clone());
            self.arrange();
        }
        let tiles = self.tiles.borrow();
        let Some(tile) = tiles.get(&tile_key) else { return };
        if !tile.camera_on.get() {
            return;
        }
        let Some((texture, rung)) = self.video.texture(frame) else { return };
        tile.picture.set_paintable(Some(&texture));
        drop(tiles);
        if let Some(window) = self.share_windows.borrow().get(&tile_key) {
            window.show(&texture);
        }
        self.log_once(format!("video: received pictures drawn with {}", rung.describe()));
        let tiles = self.tiles.borrow();
        let Some(tile) = tiles.get(&tile_key) else { return };
        let started = !tile.picture.is_visible();
        tile.picture.set_visible(true);
        tile.avatar.set_visible(false);
        drop(tiles);
        if started {
            self.follow_video();
        }
    }

    // The controls over video (`call_basics::controls_hide`).

    /// Whether someone's video or a shared screen shows on the stage (one's own corner tile aside).
    fn video_on_stage(&self) -> bool {
        self.tiles.borrow().values().any(|tile| tile.picture.is_visible() && tile.frame.parent().is_some())
    }

    /// While video shows in the full view, with no pages to turn and no strip under the stage (the pill would sit over
    /// them: `call_basics::controls_float`), the controls float over the stage's foot in a dark pill, GNOME's on-screen
    /// display (`.osd`, in both styles, as the Mac's are glass), and hide a while after; otherwise they sit in the
    /// view's bottom bar under the stage, shown.
    fn follow_video(&self) {
        let strip_below = self.strip_side.get() == Some(StripSide::Below);
        let over = !self.compact_on.get() && !self.closed.get() && call_basics::controls_float(self.video_on_stage(), self.pager.is_visible(), strip_below);
        if over == self.controls_over.replace(over) {
            return;
        }
        // The focus in the controls stays on its button as they move (the Chat button, as the panel closes and the
        // strip goes to the side).
        let focused = gtk::prelude::RootExt::focus(&self.window).filter(|focus| focus.is_ancestor(&self.lower));
        if over {
            self.view.remove(&self.lower);
            self.controls_float.set_child(Some(&self.lower));
        } else {
            if let Some(source) = self.controls_timer.take() {
                source.remove();
            }
            self.controls_float.set_reveal_child(false);
            self.controls_float.set_child(None::<&gtk::Widget>);
            self.view.add_bottom_bar(&self.lower);
            self.pointer_on_controls.set(false);
        }
        self.dress_controls();
        self.show_controls();
        self.lift_over_controls();
        if let Some(focused) = focused {
            focused.grab_focus();
        }
    }

    /// The controls' looks where they are: over video the row is a pill, and each line above it (live
    /// transcription's, the status line, what is shared) a small pill of its own, shown only while it says something;
    /// under the stage, plain.
    fn dress_controls(&self) {
        let over = self.controls_over.get();
        let row = &self.controls_row;
        for class in ["osd", "call-controls-pill"] {
            if over {
                row.add_css_class(class);
            } else {
                row.remove_css_class(class);
            }
        }
        let margin = if over { 0 } else { 12 };
        row.set_margin_top(margin);
        row.set_margin_bottom(margin);
        self.lower.set_spacing(if over { 6 } else { 0 });
        for line in [&self.caption, &self.status, &self.sharing_label] {
            for class in ["osd", "call-controls-line"] {
                if over {
                    line.add_css_class(class);
                } else {
                    line.remove_css_class(class);
                }
            }
            line.set_halign(if over { gtk::Align::Center } else { gtk::Align::Fill });
        }
        self.dress_status();
    }

    /// The status line, which empties rather than hides, shows over video only while it says something, so no empty
    /// pill floats there.
    fn dress_status(&self) {
        let shown = !self.controls_over.get() || !self.status.label().is_empty();
        if self.status.is_visible() != shown {
            self.status.set_visible(shown);
        }
    }

    /// The pointer moved, a key was pressed, the window came forward or the controls began to say something: they
    /// show, and over video hide again a while after.
    fn show_controls(&self) {
        if !self.controls_over.get() {
            self.view.set_reveal_bottom_bars(true);
            return;
        }
        self.controls_float.set_reveal_child(true);
        if let Some(source) = self.controls_timer.take() {
            source.remove();
        }
        let weak = self.me.borrow().clone();
        let source = glib::timeout_add_local_once(Duration::from_millis(mini_call::CONTROLS_HIDE_MS), move || {
            if let Some(this) = weak.upgrade() {
                this.controls_timer.take();
                this.hide_controls();
            }
        });
        *self.controls_timer.borrow_mut() = Some(source);
    }

    /// The timer ran out: the controls hide unless something holds them up. A screen reader is asked each time, so
    /// one started during the call counts.
    fn hide_controls(&self) {
        let held = call_basics::ControlsHeld {
            menu_open: self.controls_menus.borrow().iter().any(|menu| menu.is_active()),
            keyboard_inside: self.controls_focus.get() && self.keyboard_used.get(),
            screen_reader: false,
            saying: [&self.caption, &self.status, &self.sharing_label].iter().any(|label| label.is_visible() && !label.label().is_empty()),
            pointer_on: self.pointer_on_controls.get(),
        };
        if !call_basics::controls_hide(self.controls_over.get(), held) {
            return;
        }
        let weak = self.me.borrow().clone();
        crate::util::ask_screen_reader(move |screen_reader| {
            let Some(this) = weak.upgrade() else { return };
            // Moved meanwhile: the timer runs again.
            if screen_reader || this.controls_timer.borrow().is_some() || !this.controls_over.get() {
                return;
            }
            this.controls_float.set_reveal_child(false);
        });
    }

    /// The toasts, a corner tile at the stage's foot the pill would cover, and the names it would cover sit above the
    /// pill while it shows over video, so none hides under it.
    fn lift_over_controls(&self) {
        self.centre_on_stage();
        let covered = self.covered();
        let lift = covered.map_or(0, |pill| (self.stage_overlay.height() as f32 - pill.y()).ceil() as i32);
        self.toasts.set_margin_bottom(lift);
        let bottom = self.corner_bottom.get();
        let corner_covered = covered.is_some_and(|pill| {
            self.corner.compute_bounds(&self.stage_overlay).is_none_or(|corner| corner.x() < pill.x() + pill.width() && corner.x() + corner.width() > pill.x())
        });
        self.corner.set_margin_bottom(match (self.corner.valign() == gtk::Align::End, corner_covered) {
            (false, _) => 0,
            (true, true) => bottom + lift,
            (true, false) => bottom,
        });
        self.lift_names();
    }

    /// The floating pill and the toasts are centred on the stage alone, never over a strip at its side: what the
    /// strip takes of the stage's area, from its left and its right edge. Nothing without a strip at the side, and
    /// nothing while the pill would not fit beside it (a window just wide enough for the strip at the side), where it
    /// is centred on the whole area as before rather than cut.
    fn strip_insets(&self) -> (i32, i32) {
        if self.strip_side.get() != Some(StripSide::Side) || self.stage.visible_child_name().as_deref() != Some("stage") {
            return (0, 0);
        }
        let Some(main) = self.stage_main.compute_bounds(&self.stage_overlay) else { return (0, 0) };
        let total = self.stage_overlay.width();
        let left = (main.x().round() as i32).clamp(0, total);
        let right = (total - (main.x() + main.width()).round() as i32).clamp(0, total - left);
        let (_, natural_width, _, _) = self.lower.measure(gtk::Orientation::Horizontal, -1);
        if natural_width > total - left - right - 2 * PILL_MARGIN {
            return (0, 0);
        }
        (left, right)
    }

    /// Puts the floating pill and the toasts over the stage alone, beside a strip at its side (`strip_insets`).
    fn centre_on_stage(&self) {
        let (left, right) = self.strip_insets();
        let (start, end) = if self.stage_overlay.direction() == gtk::TextDirection::Rtl { (right, left) } else { (left, right) };
        if self.controls_float.margin_start() != PILL_MARGIN + start || self.controls_float.margin_end() != PILL_MARGIN + end {
            self.controls_float.set_margin_start(PILL_MARGIN + start);
            self.controls_float.set_margin_end(PILL_MARGIN + end);
        }
        if self.toasts.margin_start() != start || self.toasts.margin_end() != end {
            self.toasts.set_margin_start(start);
            self.toasts.set_margin_end(end);
        }
    }

    /// What the pill covers of the stage while it shows over video, in the stage's coordinates: centred at the foot of
    /// the stage alone (`strip_insets`), [`PILL_MARGIN`] from it, as wide as its widest line. Measured rather than read
    /// from its allocation, so it holds before the pill is laid out.
    fn covered(&self) -> Option<gtk::graphene::Rect> {
        if !self.controls_over.get() || !self.controls_float.reveals_child() || !self.lower.is_visible() {
            return None;
        }
        let (left, right) = self.strip_insets();
        let (stage_width, stage_height) = (self.stage_overlay.width(), self.stage_overlay.height());
        let room = stage_width - left - right;
        let (_, natural_width, _, _) = self.lower.measure(gtk::Orientation::Horizontal, -1);
        let width = natural_width.min((room - 2 * PILL_MARGIN).max(0));
        let (_, height, _, _) = self.lower.measure(gtk::Orientation::Vertical, width);
        let (x, y) = (left + (room - width) / 2, stage_height - PILL_MARGIN - height);
        Some(gtk::graphene::Rect::new(x as f32, y as f32, width as f32, height as f32))
    }

    /// A tile's name at its foot sits above the controls while they cover it, and back at the foot when they go: only
    /// the names they would cover move. One's own tile in its corner moves with the corner.
    fn lift_names(&self) {
        let covered = self.covered();
        let tiles = self.tiles.borrow();
        let cornered = self.own_tile.frame.parent().as_ref() == Some(self.corner.upcast_ref());
        // Back in its corner, one's own name goes back to its foot (the corner itself is lifted).
        if cornered && self.own_tile.label.margin_bottom() != NAME_MARGIN {
            self.own_tile.label.set_margin_bottom(NAME_MARGIN);
        }
        let shown = tiles.values().chain((!cornered).then_some(&self.own_tile));
        for tile in shown {
            let margin = covered.and_then(|covered| {
                let frame = tile.frame.compute_bounds(&self.stage_overlay)?;
                // The label's border box (its pill), as `width` leaves out its padding.
                let label = tile.label.compute_bounds(&self.stage_overlay)?;
                let (left, right) = (label.x(), label.x() + label.width());
                let beside = right <= covered.x() || left >= covered.x() + covered.width();
                let foot = frame.y() + frame.height();
                // Never out of its own tile (a short tile in the strip under the stage).
                let highest = (frame.height() - label.height()) as i32 - NAME_MARGIN;
                (!beside && foot > covered.y()).then(|| ((foot - covered.y()).ceil() as i32 + NAME_MARGIN).min(highest))
            });
            let margin = margin.unwrap_or(NAME_MARGIN).max(NAME_MARGIN);
            if tile.label.margin_bottom() != margin {
                tile.label.set_margin_bottom(margin);
            }
        }
    }

    /// The names, the corner tile and the toasts follow once the tiles have their new places (an arrangement or the
    /// stage's size changed): after the next frame is drawn, as an idle can run before the layout.
    fn lift_soon(&self) {
        let weak = self.me.borrow().clone();
        let Some(clock) = self.window.frame_clock() else {
            glib::idle_add_local_once(move || {
                if let Some(this) = weak.upgrade() {
                    this.lift_over_controls();
                }
            });
            return;
        };
        let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
        let once = handler.clone();
        let id = clock.connect_after_paint(move |clock| {
            if let Some(id) = once.take() {
                clock.disconnect(id);
            }
            if let Some(this) = weak.upgrade() {
                this.lift_over_controls();
            }
        });
        *handler.borrow_mut() = Some(id);
        self.stage_overlay.queue_draw();
    }

    /// The controls stay while the keyboard is in them or one of their menus is open, and show when they begin to
    /// say something (live transcription's line, a status line, what is shared), or while the pointer rests on them;
    /// the toasts, the corner tile and the names follow the pill as it shows and hides.
    fn wire_controls_over(self: &Rc<Self>, controls: &gtk::Box) {
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.controls_focus.set(true);
                this.show_controls();
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.controls_focus.set(false);
                this.show_controls();
            }
        ));
        self.lower.add_controller(focus);
        // Each control, or a pair of them (a button and its menu).
        let mut candidates = Vec::new();
        let mut next = controls.first_child();
        while let Some(control) = next {
            next = control.next_sibling();
            let mut inner = control.first_child();
            while let Some(child) = inner {
                inner = child.next_sibling();
                candidates.push(child);
            }
            candidates.push(control);
        }
        let mut menus = Vec::new();
        for menu in candidates.into_iter().filter_map(|widget| widget.downcast::<gtk::MenuButton>().ok()) {
            menu.connect_active_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.show_controls()
            ));
            menus.push(menu);
        }
        *self.controls_menus.borrow_mut() = menus;
        for label in [&self.caption, &self.status, &self.sharing_label] {
            let said = glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |label: &gtk::Label| {
                    if label.is_visible() && !label.label().is_empty() {
                        this.show_controls();
                    }
                }
            );
            label.connect_label_notify(said.clone());
            label.connect_visible_notify(said);
        }
        self.status.connect_label_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.dress_status()
        ));
        // The pointer resting on the pill holds it up; leaving it starts the wait again.
        let pointer = gtk::EventControllerMotion::new();
        pointer.connect_enter(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _| this.pointer_on_controls.set(true)
        ));
        pointer.connect_leave(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.pointer_on_controls.set(false);
                this.show_controls();
            }
        ));
        self.lower.add_controller(pointer);
        self.controls_float.connect_reveal_child_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.lift_over_controls()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_view_comes_back_within_its_monitor() {
        let saved = SavedSize { width: 1800, height: 1100, maximized: false, fullscreen: false };
        assert_eq!(saved.fitting((1280, 800)), (1216, 736), "a size from a larger monitor fits this one, a top bar's room kept");
        let small = SavedSize { width: 900, height: 600, ..saved };
        assert_eq!(small.fitting((1280, 800)), (900, 600), "a size that fits is kept");
        assert_eq!(saved.fitting((300, 200)), (crate::compact::WIDTH, crate::compact::HEIGHT), "never below the compact size");
    }
}
