//! The keyboard: a layer-shell panel driven by the mouse. Text goes through
//! the Wayland input method when a text field is focused, uinput otherwise.

use std::time::{Duration, Instant};

use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop, LoopHandle, RegistrationToken,
            channel::{self, Channel, Sender},
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            backend::ObjectData,
            globals::registry_queue_init,
            protocol::{wl_callback, wl_keyboard, wl_output, wl_pointer, wl_region, wl_seat, wl_shm, wl_surface, wl_touch},
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keymap, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler, cursor_shape::CursorShapeManager},
        relative_pointer::{RelativeMotionEvent, RelativePointerHandler, RelativePointerState},
        touch::TouchHandler,
    },
    shell::{
        WaylandSurface,
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use std::sync::Arc;
use tiny_skia::{Pixmap, PixmapMut};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::input_method::zv1::client::{
    zwp_input_method_context_v1::{self, ZwpInputMethodContextV1},
    zwp_input_method_v1::{self, ZwpInputMethodV1},
    zwp_input_panel_surface_v1::{self, ZwpInputPanelSurfaceV1},
    zwp_input_panel_v1::ZwpInputPanelV1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::ZwpRelativePointerV1;
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::XdgActivationV1,
};

use crate::config::{Config, ModifierTap, ThemeChoice, data_dir};
use crate::feedback::Feedback;
use crate::icons::Icons;
use crate::keymap::SystemKeymap;
use crate::keys::Keys;
use crate::layout::{self, Action, Key, Kind, Rect, SUGGESTION_SLOTS, Target};
use crate::modifiers::Latch;
use crate::predict::{self, Predictor};
use crate::render::{Renderer, Rgba, rgba_to_argb};
use crate::sink::{Notice, Sent, Sink};
use crate::theme::{DARK, LIGHT, Palette};
use crate::typing::{Output, Typing, Unconfirmed};
use crate::{Msg, ipc, kde, tray};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// Holding a modifier this long arms it (or locks it, or turns it off).
const LONG_PRESS: Duration = Duration::from_millis(500);
/// How long the keyboard waits after a text field loses focus before an
/// auto-hide, so moving to the next field doesn't make it flicker.
const AUTO_HIDE_DELAY: Duration = Duration::from_millis(300);
/// How long a text field has to keep focus before auto-show opens the keyboard.
const AUTO_SHOW_DELAY: Duration = Duration::from_millis(150);
/// At most one willShowOnActive ask per this span for context commits.
const COMMIT_ASK_INTERVAL: Duration = Duration::from_millis(300);
/// A commit this soon after our own output is its echo, not a request.
const OWN_ECHO_WINDOW: Duration = Duration::from_millis(1000);
/// The paste chip's stay in the strip after a copy — GBoard's pace.
const CLIPBOARD_TTL: Duration = Duration::from_secs(60);
/// The picker's text size as a fraction of the key font — list text
/// reads smaller than key labels, like Klipper's popup.
const CLIP_FONT: f32 = 0.72;
/// Inset on each side of a picker row, in surface units.
const CLIP_PAD: f32 = 10.0;

/// Tour card text: the body matches the strip's small font, the title
/// a step up; `TOUR_PAD` is the card's own inset.
const TOUR_TITLE: f32 = 0.9;
const TOUR_BODY: f32 = 0.72;
const TOUR_PAD: f32 = 12.0;

/// What a tour card rings. `Float` anchors nothing — the card sits
/// mid-board; `Altcodes` resolves to the Alt key only while the
/// setting is on (skipped otherwise, like any anchor not on the
/// board).
#[derive(Clone, Copy)]
enum TutorialAnchor {
    Float,
    Target(Target),
    /// A board key by its modifier name — Alt and Super live in the
    /// key rows, not the strip.
    Modifier(&'static str),
    Altcodes,
    /// The login-screen card — floats, but only appears when the probe
    /// says the greeter could run NebulaKeys and isn't yet.
    LoginScreen,
}

/// One card in the first-run tour: what it says and what it points at.
struct TutorialStep {
    anchor: TutorialAnchor,
    title: &'static str,
    body: &'static str,
}

/// The card's two buttons; `Next` reads "Done" on the last card.
#[derive(Clone, Copy, PartialEq)]
enum TutorialBtn {
    Skip,
    Next,
}

/// The first-run tour, in order. Each anchored card points at a live
/// hit rect; float cards bookend it.
const TUTORIAL: &[TutorialStep] = &[
    TutorialStep {
        anchor: TutorialAnchor::Float,
        title: "Welcome to NebulaKeys",
        body: "A quick tour of the unusual bits — everything else works like any touch keyboard.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Target(Target::Move),
        title: "The grip",
        body: "Drag to move the keyboard. Hold it to switch modes — floating, split or docked.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Target(Target::Resize),
        title: "Resize",
        body: "Drag the corner to grow or shrink the keyboard. A right-drag sizes it freely.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Target(Target::Numpad),
        title: "Number pad",
        body: "Tap to pin the number pad on for any field; tap it — or abc — again to let go.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Target(Target::Emoji),
        title: "Emoji",
        body: "Opens the emoji picker: scroll or drag the grid — the categories are on the left, and your recently used come first.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Target(Target::Clipboard),
        title: "Clipboard",
        body: "Tap for your recent copies — tap one to paste it. Hold to open the System Clipboard.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Target(Target::Settings),
        title: "Settings",
        body: "Every option lives in System Settings — including a replay of this tour.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Modifier("Super"),
        title: "Hold to lock",
        body: "Hold Super — or another modifier — to keep it on; its corner hints name the shortcuts it fires. Tap it again to let go.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Altcodes,
        title: "Altcodes",
        body: "Alt + digits type altcodes the Windows way; Alt + “+” starts a hex code.",
    },
    TutorialStep {
        anchor: TutorialAnchor::LoginScreen,
        title: "On the login screen",
        body: "NebulaKeys can open at the sign-in screen — nothing typed there is ever learned. Change this anytime in Settings → Advanced.",
    },
    TutorialStep {
        anchor: TutorialAnchor::Float,
        title: "That's the tour",
        body: "All of this and more is in System Settings → NebulaKeys. Happy typing.",
    },
];

/// A laid-out tour card: where it floats, the rect it rings, and its
/// button rects — all logical px.
struct TutorialLayout {
    card: Rect,
    anchor: Option<Rect>,
    /// The card sits below its anchor (tail on its top edge).
    below: bool,
    body: Vec<String>,
    title_y: f32,
    body_y: f32,
    body_lh: f32,
    skip: Rect,
    next: Rect,
}

/// KWin's VirtualKeyboard show policy: 0 never, 1 non-mouse input
/// (touch, tablet, stylus), 2 any input.
const VKB_MODE_NEVER: i32 = 0;
/// The most of the screen's height the keyboard takes on the lock screen.
const LOCK_SCREEN_HEIGHT: f32 = 0.33;
const MIN_W: u32 = 420;
const MIN_H: u32 = 170;
/// Upper bound for a saved size, before any output is known to fit it to.
const MAX_SIDE: u32 = 8192;
/// Recents on the 🕘 page: it fills at most a section of the emoji grid.
const EMOJI_RECENT_MAX: usize = 90;
/// The emoji window's height in row units — plus the pinned nav row it
/// takes the space the letters pane's five rows use, so the cells sit
/// slightly tighter than keys.
/// The window pad's layout weight: the letters pane leaves 4.0 units of
/// rows height once the strip and nav row are spoken for, so the emoji
/// window takes exactly that — the keys around it stay keyboard-sized.
const EMOJI_PAD: f32 = 4.0;
/// Emoji rows visible in the window at once — cells are 4/5 of a key
/// unit tall, a little denser than the key grid.
const EMOJI_VIS: f32 = 5.0;
/// Emoji grid row heights in units — headers are slimmer than cell rows.
const EMOJI_ROW_H: f32 = 0.85;
const EMOJI_HDR_H: f32 = 0.5;

/// Tracing for the press/popup/sink path: on while `data_dir()/debug`
/// exists, appending to `debug.log` next to it. A file, so it needs no
/// restart and works however the daemon was launched.
fn dlog(msg: impl std::fmt::Display) {
    use std::io::Write;
    let dir = crate::config::data_dir();
    if dir.join("debug").exists()
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("debug.log"))
    {
        let _ = writeln!(file, "{msg}");
    }
}

enum Drag {
    /// Moved with relative pointer deltas (surface-local positions shift as it moves).
    Move { offset: (f64, f64), start_margin: (i32, i32) },
    /// Moved by absolute positions, for pointers that send no relative motion
    /// (tablets, touchscreens, VM pointers): `grab` is where the handle was
    /// taken, surface-local.
    MoveAbsolute { grab: (f64, f64) },
    /// Moves the bottom-right corner, where the grip is. The top-left corner
    /// stays put, so surface-local positions stay valid. Keeps square keys
    /// unless `free`. On the floating split sideways scales the clusters
    /// (`start_w`, the config width) and vertical moves the top edge.
    Resize { start_local: (f64, f64), start_size: (u32, u32), start_w: f32, free: bool },
    /// Scrolls the emoji pane's grid; `last_y` is the pointer's previous
    /// position, deltas moving the window's offset row by row.
    Emoji { last_y: f64 },
    /// Scrolls the clipboard picker's list the same direct-follow way.
    Clip { last_y: f64 },
    /// Scrolls the category rail; the same direct-follow model as the
    /// main grid's drag, on the rail's own offset.
    Rail { last_y: f64 },
    /// The docked grip: sideways sizes the key area (the split's
    /// clusters), up/down the dock's height.
    Dock { start_local: (f64, f64), start_size: (u32, u32), split: bool },
    /// The docked move grip: sideways slides the centred key area along
    /// the dock, to a remembered `dock_x`.
    DockMove { start_local: (f64, f64), start_x: i32 },
}

/// A held key: a long press if it stays down, a tap if released first.
struct Hold {
    token: RegistrationToken,
    row: usize,
    index: usize,
    kind: HoldKind,
}

enum HoldKind {
    /// A modifier: firing is its long press.
    Modifier,
    /// A character, held back uncommitted: firing opens its alternates
    /// popup, carrying the press's output for a tap to send or a pick to
    /// replace in `word` only — the field never saw it, so nothing is
    /// ever taken back.
    Popup(PendingPress),
    /// An emoji cell: a long press has no alternates — it never fires.
    /// The release commits the emoji where the finger ended; a drag
    /// turned into a scroll instead.
    Emoji(PendingPress),
    /// A rail icon: the section jump waits for the release, so a drag
    /// through the rail scrolls it instead of jumping on the press.
    Cat(&'static str),
    /// The spacebar: firing starts the cursor slide; released first it's
    /// a tap, so the key types on release like a modifier's.
    Cursor,
    /// The move grip: staying inside the deadzone until the timer fires
    /// opens the layout switcher; a drag out of it becomes the move.
    Layout,
}

/// What a character press computed but did not send: held back while its
/// long press could still become a popup pick. Committed on tap-release,
/// or swapped for the pick — so the field never has to take a character
/// back.
struct PendingPress {
    /// The text the press computed; `word` already recorded it.
    typed: String,
    outputs: Vec<Output>,
}

/// Holding the spacebar: horizontal drags emit arrows (`spacebar_cursor`).
/// `swipe_deadzone` pixels do nothing; `spacebar_accel` scales the count by
/// how far the drag has gone, so a long flick covers more text.
struct CursorSlide {
    /// The drag's start x; re-anchored to the deadzone's edge, so crossing
    /// it doesn't emit a burst of arrows.
    anchor: f64,
    /// Whether the deadzone was crossed and the anchor moved.
    armed: bool,
    /// Arrows emitted so far, signed by direction.
    emitted: i32,
    /// Logical pixels per arrow before acceleration.
    step: f64,
    /// Acceleration: `accel` × distance-in-steps more arrows (0 = linear).
    accel: f64,
}

/// A popup item: what it shows, and what picking it emits — text for
/// alternates, a raw key code for nav picks (Home on ←'s hold).
#[derive(Clone)]
struct AltItem {
    label: String,
    code: Option<u16>,
}

/// The alternates strip a character's long press opened: sliding picks a
/// cell, and on release the pick goes out instead of the held-back press.
struct Popup {
    row: usize,
    index: usize,
    /// The press's held-back output: a pick replaces it in `word`, and a
    /// popup lost to a second finger commits it as a tap.
    pending: PendingPress,
    items: Vec<AltItem>,
    /// The cell under the pointer. `Some` right away under
    /// `hold_alternates`: a hold-and-release types the hinted item.
    selected: Option<usize>,
}

/// The layout switcher the move grip's hold opens: sliding picks a mode,
/// releasing applies it.
struct ModeMenu {
    /// The cell under the pointer — release applies it.
    selected: Option<usize>,
}

/// A clipboard-picker row laid out: its wrapped lines, its height.
type ClipRow = (Vec<String>, f32);
/// The picker laid out: its rect, a text line's height, the rows.
/// The picker's layout: box rect, line height, how far the content
/// scrolls past the box, and each row's wrapped lines + height.
type ClipLayout = (Rect, f32, f32, Vec<ClipRow>);

/// The menu's modes: `(mode, split)` and the glyph drawn in its cell.
const MODE_MENU: [(&str, bool, &str); 4] =
    [("floating", false, "@float"), ("floating", true, "@fsplit"), ("docked", false, "@dock"), ("docked", true, "@split")];

pub struct App {
    conn: Connection,
    qh: QueueHandle<App>,
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    cursor_shapes: Option<CursorShapeManager>,
    cursor_device: Option<WpCursorShapeDeviceV1>,
    loop_handle: LoopHandle<'static, App>,

    layer: Option<LayerSurface>,
    /// KWin shows only input-method panels over the lock screen, not layer
    /// surfaces. While the screen is locked the keyboard is drawn on one of
    /// these instead of the layer surface (only when KWin runs us as its
    /// input method, so it can type into the password field).
    input_panel: Option<ZwpInputPanelV1>,
    lock_panel: Option<(wl_surface::WlSurface, ZwpInputPanelSurfaceV1)>,
    /// `mode = docked`: the keyboard as an input-method panel like the
    /// lock screen's — KWin docks it at the bottom and slides windows up.
    dock: Option<(wl_surface::WlSurface, ZwpInputPanelSurfaceV1)>,
    /// The keyboard's size on the lock screen (smaller, so it doesn't cover
    /// the password field). The saved size is left alone.
    lock_size: (u32, u32),
    /// The screen is locked and the floating keyboard has stepped aside for
    /// the lock-screen panel (which may be missing for a moment, while its
    /// output is replaced).
    screen_locked: bool,
    /// The output the lock-screen panel was made for.
    lock_output: Option<wl_output::WlOutput>,
    pool: Option<SlotPool>,
    configured: bool,
    scale: i32,
    /// Fractional scaling (wp_fractional_scale_v1 + wp_viewporter): KWin's
    /// preferred scale in 120ths, 0 until it says. With it the buffer is drawn
    /// at the exact output scale instead of rounded up and shrunk by KWin.
    fractional_manager: Option<WpFractionalScaleManagerV1>,
    viewporter: Option<WpViewporter>,
    fractional: Option<(WpFractionalScaleV1, WpViewport)>,
    scale120: u32,
    frame_pending: bool,
    dirty: bool,

    pointer: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    /// The finger whose press is being handled, if any. Another one that
    /// lands on a key takes over (see `TouchHandler::down`).
    finger: Option<i32>,
    /// Fingers still touching the panel after handing off their key press.
    /// Only modifiers keep acting, but every contact protects the controls.
    other_fingers: Vec<(i32, Option<u16>)>,
    /// The active finger's long press has fired, but is still cancelable.
    touch_cycle: Option<(u16, Latch)>,
    pointer_serial: u32,
    /// The seat, and the serial of the last press on it: what an activation
    /// token needs to prove a user asked for the settings window.
    seat: Option<wl_seat::WlSeat>,
    press_serial: u32,
    /// Wayland's activation handshake, used to bring settings forward.
    activation: Option<XdgActivationV1>,
    /// A token is being minted for the settings gear: its press is done when
    /// `Done` (or the fallback timer) arrives.
    settings_token: Option<XdgActivationTokenV1>,
    relative_state: RelativePointerState,
    relative_pointer: Option<ZwpRelativePointerV1>,
    /// When relative motion last arrived: a recent one means the pointer is a mouse.
    last_relative: Option<Instant>,
    /// The output the panel is on (from wl_surface.enter); its size bounds the panel.
    panel_output: Option<wl_output::WlOutput>,
    /// The global shortcuts kglobalacceld reported for `shortcut_mask`'s
    /// modifier combo, as (key code, name): real bindings for the corner
    /// hints an armed modifier shows.
    shortcut_hints: Vec<(u16, String)>,
    /// Qt modifier bits the hints were fetched for; 0 while none is armed.
    shortcut_mask: i32,
    /// kglobalacceld answered for the current mask.
    shortcut_ready: bool,
    learned_save_pending: bool,
    /// Finished words waiting for their field to show them.
    unconfirmed: Unconfirmed,
    /// The config changed and is saved after the current events (not mid-drag).
    config_dirty: bool,
    /// A margin change is in flight; positions until KWin confirms it may be stale.
    move_sync_pending: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// Where the event being handled is: the mouse's position or a finger's.
    pointer_pos: (f64, f64),
    /// Where the mouse rests on the keyboard, as far as we know.
    mouse_pos: (f64, f64),
    hover: Option<Target>,
    pressed: Option<Target>,
    drag: Option<Drag>,
    /// The held key's repeat timer, and the key's code.
    repeat: Option<(RegistrationToken, u16)>,
    /// A key being held: released before `LONG_PRESS` it's a click/tap.
    hold: Option<Hold>,
    /// The alternates popup a character's long press opened.
    popup: Option<Popup>,
    /// The layout switcher the move grip's hold opened.
    mode_menu: Option<ModeMenu>,
    /// Fn is armed and row 0 currently shows F1–F12 (see `layout_hits`).
    fn_armed: bool,
    /// The tail row currently carries the split's two spacebars.
    split_tail: bool,
    /// The resize grip's last tap: a second inside the double-tap window
    /// resets the size instead of starting a drag.
    resize_tap_at: Option<Instant>,
    /// A held spacebar's cursor slide (`spacebar_cursor`).
    cursor_slide: Option<CursorSlide>,
    /// A held Backspace sliding left (`backspace_swipe`): the x the last
    /// word delete fired at, and the logical pixels between them.
    backspace_slide: Option<(f64, f64)>,
    /// Shown because a text field got focus (auto-show), not by the user.
    auto_shown: bool,
    /// On the top layer, below the tray menu, until the pointer comes back.
    below_menu: bool,
    /// A pending auto-hide, after the text field lost focus.
    auto_hide: Option<RegistrationToken>,
    /// A pending auto-show, after a text field got focus.
    auto_show_pending: Option<RegistrationToken>,
    /// The strip's paste chip: what was just copied and when — a tap
    /// pastes it, and the timer takes the chip down (GBoard's cue).
    clipboard: Option<(String, Instant)>,
    clipboard_timer: Option<RegistrationToken>,
    /// The clipboard picker's items while it's up — a row tap pastes.
    clip_menu: Option<Vec<String>>,
    /// The picker's scroll offset, in surface units — the list lives in
    /// a fixed box and wheels through.
    clip_scroll: f32,
    /// The picker row a press armed: the release pastes it, a drag
    /// converts to a scroll instead.
    clip_down: Option<usize>,
    /// The strip clipboard key's tap-vs-hold: the hold opens Klipper.
    clipboard_hold: Option<RegistrationToken>,
    clipboard_held: bool,

    tx: Sender<Msg>,
    /// KDE's tablet mode, last reported (no TabletModeManager → false).
    tablet_mode: bool,
    /// Whether KWin's virtual keyboard is being asked to show.
    vkb_visible: bool,
    /// Shown because KWin asked for the virtual keyboard itself (its
    /// Virtual Keyboard button or forceActivate): hidden when that goes.
    vkb_shown: bool,
    /// Activates so far: ties a willShowOnActive answer to its focus.
    activate_serial: u64,
    /// The Activate whose willShowOnActive answer we're waiting for.
    will_show_pending: Option<u64>,
    /// KWin's raw answer for the latest Activate. Some(true) means KWin
    /// wants the keyboard for this focus (touch, stylus, a forceActivate —
    /// also a re-tap on a field that still has focus): a request that opens
    /// it whatever auto-show says. None: unanswered yet, or not asked.
    will_show_answer: Option<bool>,
    /// KWin's answer for the latest Activate, unanswered counting as a
    /// normal focus (None: unanswered/old KWin).
    will_show: Option<bool>,
    /// When a context commit last triggered a willShowOnActive ask: a
    /// re-tap on a focused field reaches us only as a commit, but so does
    /// every ordinary state push, so the asks are rate-limited.
    last_commit_ask: Option<Instant>,
    /// When we last sent a field its text: a commit echoing our own typing
    /// isn't an outside request.
    own_output_at: Option<Instant>,

    keymap: Option<SystemKeymap>,
    group: u32,
    sink: Sink,

    /// What the board shows: `alpha`, or the symbols pane while it's up.
    rows: layout::Layout,
    /// The main layout, rebuilt when the keymap's shape changes.
    alpha: layout::Layout,
    /// Loaded panes by name (symbols presets, emoji pages).
    panes: std::collections::HashMap<String, layout::Layout>,
    /// The pane `rows` currently shows — `None` on the alpha layout.
    pane_active: Option<String>,
    /// Which symbols preset `?123` opens (or an emoji page after a jump).
    pane_name: String,
    /// The focused field's zwp_text_input_v3 content purpose — adaptive
    /// layouts pick a pane from it (0 is normal/unreported).
    field_purpose: u32,
    /// `ABC` on an adaptive pane mutes it until the field's kind changes —
    /// the user asked for letters.
    adaptive_off: bool,
    /// The strip's `123` key pins the numpad on for fields that don't
    /// report a number kind (a spreadsheet, a plain text field). A
    /// manual lock: it survives hide/show and field changes — only this
    /// key's tap, or `abc` on the pad, lets go.
    pane_lock: bool,
    /// Which of the pad family's pages a lock shows — `numpad` or its
    /// `sym` page, `numpad-symbols`.
    lock_pane: String,
    /// A pane narrower than the alpha layout (the number field's numpad)
    /// shrinks the floating keyboard to fit; `None` draws it at the
    /// configured size.
    adaptive_size: Option<(u32, u32)>,
    /// The 🕘 page's emoji, newest first.
    emoji_recent: Vec<String>,
    /// The emoji pane's full scrollable grid: recents, then each
    /// category's rows in `EMOJI_CATS` order — header rows between.
    emoji_grid: Vec<Vec<Key>>,
    /// Each grid row's top edge, in units — cell rows are `EMOJI_ROW_H`,
    /// headers `EMOJI_HDR_H`.
    emoji_offsets: Vec<f32>,
    /// The grid's full height in units.
    emoji_total: f32,
    /// `(pane name, top edge)` per emoji grid section, recents first.
    emoji_cats: Vec<(String, f32)>,
    /// The grid offset at the window's top edge, in units — fractional
    /// for smooth scrolling.
    emoji_scroll: f64,
    /// The category rail's offset, in icon cells — it scrolls on its
    /// own surface, independent of the grid's.
    rail_scroll: f64,
    /// Where the press landed — a drag's deadzone measures from here.
    press_at: (f64, f64),
    /// What the current press types, by key code: a one-shot Shift is
    /// spent before the draw, so the preview can't re-read the keycap.
    press_typed: Option<(u16, String)>,
    /// Session icon-theme lookups for logo labels (Super's logo).
    icons: Icons,
    /// Modifiers, Caps, the word being typed: what a click types.
    typing: Typing,

    predictor: Predictor,
    /// The suggestions in rank order; `suggestion_index` lays them out
    /// on the strip's slots from the middle out.
    suggestions: Vec<Option<String>>,
    /// The strip as it was before a key that Backspace can undo (a misclicked
    /// digit or symbol), so undoing it brings back the same order.
    undo_slots: Option<Vec<Option<String>>>,

    /// Settings, and the panel's position and size (x, y, width, height).
    config: Config,
    /// The click and rumble on each key press.
    feedback: Feedback,
    tray: Option<ksni::blocking::Handle<tray::Tray>>,
    renderer: Renderer,
    hits: Vec<(Rect, Target)>,
    /// Whether the surface's input region is the split keys' union —
    /// set by `apply_input_region`, reset when the surface is remade.
    region_split: bool,
    /// Whether an overlay (popup, mode menu) was folded into the input
    /// region the last time it was applied — a state change recomputes.
    region_overlay: bool,
    /// The docked surface's input region when the key area is narrower
    /// than the output: `Some((x, width))` — clicks in the margins pass
    /// through like the split gap's.
    region_area: Option<(f32, f32)>,
    /// The first-run tour's current step — while `Some`, every press is
    /// swallowed and only the card's Skip/Next buttons act.
    tutorial: Option<usize>,
    /// The tour card's armed button — a release on it commits.
    tutorial_press: Option<TutorialBtn>,
    /// A tour asked to start once live hit rects exist (set before the
    /// surface configures, or while hidden).
    tutorial_want: bool,
    /// The tour already ran — `data_dir()/tutorial-seen` exists.
    tutorial_seen: bool,
    /// Desktop prefers dark (from the portal); used when the theme follows the system.
    system_dark: bool,
    /// The desktop's KDE colour scheme, for the "Match system theme" option.
    system_colors: Option<Palette>,
    exit: bool,
}

// ---------------------------------------------------------------- input method

struct ImData;
struct ImContextData;

/// User data for protocol objects that send no events NebulaKeys needs.
struct ProtocolData;

impl Dispatch2<OrgKdeKwinFakeInput, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &OrgKdeKwinFakeInput,
        _: <OrgKdeKwinFakeInput as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<XdgActivationV1, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &XdgActivationV1,
        _: <XdgActivationV1 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpFractionalScaleManagerV1, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<ZwpInputPanelV1, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpInputPanelV1,
        _: <ZwpInputPanelV1 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<ZwpInputPanelSurfaceV1, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &ZwpInputPanelSurfaceV1,
        _: <ZwpInputPanelSurfaceV1 as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpViewporter, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &WpViewporter,
        _: <WpViewporter as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpViewport, App> for ProtocolData {
    fn event(&self, _: &mut App, _: &WpViewport, _: <WpViewport as wayland_client::Proxy>::Event, _: &Connection, _: &QueueHandle<App>) {}
}
impl Dispatch2<wl_region::WlRegion, App> for ProtocolData {
    fn event(
        &self,
        _: &mut App,
        _: &wl_region::WlRegion,
        _: <wl_region::WlRegion as wayland_client::Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
    }
}
impl Dispatch2<WpFractionalScaleV1, App> for ProtocolData {
    fn event(&self, app: &mut App, _: &WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && scale != app.scale120
        {
            app.scale120 = scale;
            app.pool = None;
            app.dirty = true;
        }
    }
}

/// The xdg_activation token being minted for a settings-window launch: the
/// serial of the gear press is what KWin accepts as a raise request.
struct SettingsToken;

impl Dispatch2<XdgActivationTokenV1, App> for SettingsToken {
    fn event(
        &self,
        app: &mut App,
        token_obj: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            token_obj.destroy();
            if app.settings_token.as_ref() == Some(token_obj) {
                app.settings_token = None;
            }
            kde::open_settings(Some(token));
        }
    }
}

/// A wl_display.sync after moving the panel: once done, KWin has applied the move.
struct MoveSync;

impl Dispatch2<wl_callback::WlCallback, App> for MoveSync {
    fn event(&self, app: &mut App, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &Connection, _: &QueueHandle<App>) {
        app.move_sync_pending = false;
    }
}

impl Dispatch2<ZwpInputMethodV1, App> for ImData {
    fn event(&self, app: &mut App, _: &ZwpInputMethodV1, event: zwp_input_method_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        match event {
            zwp_input_method_v1::Event::Activate { id } => {
                app.stop_repeat_of_old_field();
                app.sink.activate(id);
                app.typing.sensitive = false;
                app.field_purpose = 0;
                app.adaptive_off = false;
                app.reset_field();
                app.field_focused();
            }
            zwp_input_method_v1::Event::Deactivate { context } => {
                let was_active = app.sink.deactivate(&context);
                if was_active {
                    app.stop_repeat_of_old_field();
                    app.reset_field();
                    app.field_unfocused();
                }
            }
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwp_input_method_v1::EVT_ACTIVATE_OPCODE => qh.make_data::<ZwpInputMethodContextV1, _>(ImContextData),
            _ => panic!("unexpected child object for zwp_input_method_v1 opcode {opcode}"),
        }
    }
}

impl Dispatch2<ZwpInputMethodContextV1, App> for ImContextData {
    fn event(
        &self,
        app: &mut App,
        ctx: &ZwpInputMethodContextV1,
        event: zwp_input_method_context_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        let was_uncertain = app.sink.text_uncertain();
        match app.sink.context_event(ctx, event) {
            // A suffix completion ("hel" + "lo ") is sent as plain text.
            // Drop it, along with any pending accent, when its prefix is gone.
            Notice::WordReset => {
                // A client can switch fields without replacing the context.
                // Ordinary cursor and surrounding-text reports are separate.
                app.stop_repeat_of_old_field();
                app.reset_field();
            }
            Notice::MovedElsewhere => app.reset_field(),
            Notice::Sensitive(sensitive) => {
                if sensitive != app.typing.sensitive {
                    app.stop_repeat_of_old_field();
                }
                app.typing.sensitive = sensitive;
                // Every content_type event lands here — the field's kind
                // may have an adaptive pane for it.
                let purpose = app.sink.content_purpose().unwrap_or(0);
                if purpose != app.field_purpose {
                    app.field_purpose = purpose;
                    app.adaptive_off = false;
                }
                // Date, time and datetime fields type digits but KWin never
                // asks for a keyboard for them, so willShowOnActive's answer
                // can't open the keyboard — treat the purpose itself as the
                // request and let auto-show's gates decide. (v1 purpose
                // numbering: 9/10/11 are date, time, datetime.)
                if matches!(purpose, 9..=11) && !app.locked() && !app.shown() && app.sink.in_field() && app.auto_show_allowed() {
                    app.will_show_pending = None;
                    app.will_show = Some(true);
                    app.queue_auto_show();
                }
                app.sync_layout();
                if sensitive {
                    // A password field: drop the word, which clears the strip now.
                    app.reset_field();
                } else {
                    app.update_suggestions();
                }
            }
            Notice::Reported => {
                app.dirty |= was_uncertain != app.sink.text_uncertain();
                app.confirm_learning(true);
                // auto_caps: an empty field or a ". " before the cursor.
                if app.sink.at_sentence_start() {
                    app.typing.sentence_start();
                    app.dirty = true;
                }
            }
            Notice::Committed => app.field_state_committed(),
            Notice::Nothing => {}
        }
    }
}

// ---------------------------------------------------------------- setup

/// How the app runs: as the keyboard, or once to render a PNG.
pub enum Mode {
    Keyboard { force_visible: bool },
    Render { path: String, theme: ThemeChoice, word: String },
}

/// Render the keyboard with default settings to a PNG (no window, tray or uinput).
pub fn render_png(path: &str, theme: ThemeChoice, word: &str) -> bool {
    run(Mode::Render { path: path.to_string(), theme, word: word.to_string() })
}

/// Returns false if the keyboard couldn't start or a render failed.
pub fn run(mode: Mode) -> bool {
    let keyboard = matches!(mode, Mode::Keyboard { .. });
    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(err) => {
            eprintln!("nebulakeys: cannot connect to a Wayland compositor ({err}). It runs in a KDE Plasma Wayland session.");
            return false;
        }
    };
    let (globals, event_queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = event_queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new().expect("event loop");
    let loop_handle = event_loop.handle();
    WaylandSource::new(conn.clone(), event_queue).insert(loop_handle.clone()).expect("wayland source");

    let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let Ok(layer_shell) = LayerShell::bind(&globals, &qh) else {
        eprintln!("nebulakeys: this compositor lacks layer-shell (zwlr_layer_shell_v1); KWin 6 has it.");
        return false;
    };
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let cursor_shapes = CursorShapeManager::bind(&globals, &qh).ok();
    let input_method = if keyboard { globals.bind::<ZwpInputMethodV1, App, ImData>(&qh, 1..=1, ImData).ok() } else { None };
    if keyboard {
        eprintln!(
            "nebulakeys: input method {}",
            if input_method.is_some() { "available (launched by KWin)" } else { "not available; sending all text as key presses" }
        );
    }
    let input_panel =
        if input_method.is_some() { globals.bind::<ZwpInputPanelV1, App, ProtocolData>(&qh, 1..=1, ProtocolData).ok() } else { None };
    // Key presses through KWin, without /dev/uinput (see keys.rs).
    let fake_input = if keyboard { globals.bind::<OrgKdeKwinFakeInput, App, ProtocolData>(&qh, 4..=5, ProtocolData).ok() } else { None };
    if keyboard {
        eprintln!("nebulakeys: key presses through {}", if fake_input.is_some() { "KWin fake input" } else { "/dev/uinput" });
    }

    // A stray start — a menu click or a manual run, no WAYLAND_SOCKET —
    // binds no input method, and without it no field ever reports focus:
    // auto-show, adaptive panes and the lock screen would all be dead.
    // If KWin's config names our desktop file, bounce the key so KWin
    // spawns the real instance, and get out of its way.
    if keyboard && std::env::var_os("WAYLAND_SOCKET").is_none() && input_method.is_none() && kde::relaunch_input_method() {
        if matches!(mode, Mode::Keyboard { force_visible: true }) {
            // A --show caller expects the keyboard; the incoming instance
            // follows start_visible, so wait for its socket and ask.
            for _ in 0..24 {
                std::thread::sleep(Duration::from_millis(250));
                if matches!(ipc::send("show"), Ok(true)) {
                    break;
                }
            }
        }
        return true;
    }

    let (tx, rx): (channel::Sender<Msg>, Channel<Msg>) = channel::channel();
    loop_handle
        .insert_source(rx, |event, _, app: &mut App| {
            if let channel::Event::Msg(msg) = event {
                app.handle_msg(msg);
            }
        })
        .expect("channel");
    let config = match &mode {
        Mode::Keyboard { .. } => {
            ipc::listen(tx.clone());
            kde::watch_layout(tx.clone());
            kde::watch_color_scheme(tx.clone());
            kde::watch_clipboard(tx.clone());
            if input_panel.is_some() {
                kde::watch_screen_lock(tx.clone());
                kde::watch_tablet_mode(tx.clone());
                kde::watch_virtual_keyboard(tx.clone());
            }
            Config::load()
        }
        // Default settings, so the image doesn't depend on anyone's config.
        Mode::Render { theme, .. } => Config { theme: *theme, opacity: 1.0, ..Config::default() },
    };
    // A hand-edited or damaged config can hold any size; a zero-sized
    // layer surface is never shown, and a huge one can't be allocated.
    let config = Config {
        width: config.width.clamp(MIN_W, MAX_SIDE),
        height: config.height.clamp(MIN_H, MAX_SIDE),
        x: config.x.max(0),
        y: config.y.max(0),
        ..config
    };
    let data_file = |name: &str| {
        std::iter::once(data_dir())
            .chain(crate::config::system_data_dirs())
            .map(|d| d.join(name))
            .chain(std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("../../data").join(name))))
            .find(|path| path.exists())
    };
    // Rendering uses the plain dictionary, never words learned from your typing.
    let learned = |name: &str| if keyboard { data_dir().join(name) } else { std::path::PathBuf::from("/dev/null") };
    let mut predictor = Predictor::load(predict::Paths {
        words: data_file("words.txt"),
        next: data_file("next.txt"),
        learned: learned("learned.txt"),
        learned_next: learned("learned_next.txt"),
    });
    if predictor.is_empty() {
        eprintln!("nebulakeys: no words.txt found; suggestions disabled");
    }
    predictor.set_use_learned(config.learning);
    let tray = if keyboard { tray::spawn(tx.clone(), &config) } else { None };
    let feedback = if keyboard {
        Feedback::new(config.key_sound, config.key_sound_volume, config.key_vibrate, config.key_vibrate_ms)
    } else {
        Feedback::disabled()
    };

    let mut app = App {
        conn: conn.clone(),
        qh: qh.clone(),
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        cursor_shapes,
        cursor_device: None,
        loop_handle,
        layer: None,
        input_panel,
        lock_panel: None,
        dock: None,
        lock_size: (0, 0),
        screen_locked: false,
        lock_output: None,
        pool: None,
        configured: false,
        scale: 1,
        fractional_manager: globals.bind(&qh, 1..=1, ProtocolData).ok(),
        viewporter: globals.bind(&qh, 1..=1, ProtocolData).ok(),
        fractional: None,
        scale120: 0,
        frame_pending: false,
        dirty: false,
        pointer: None,
        touch: None,
        finger: None,
        other_fingers: Vec::new(),
        touch_cycle: None,
        pointer_serial: 0,
        seat: None,
        press_serial: 0,
        activation: globals.bind(&qh, 1..=1, ProtocolData).ok(),
        settings_token: None,
        relative_state: RelativePointerState::bind(&globals, &qh),
        relative_pointer: None,
        last_relative: None,
        panel_output: None,
        shortcut_hints: Vec::new(),
        shortcut_mask: 0,
        shortcut_ready: false,
        learned_save_pending: false,
        unconfirmed: Unconfirmed::default(),
        config_dirty: false,
        move_sync_pending: false,
        keyboard: None,
        pointer_pos: (0.0, 0.0),
        mouse_pos: (0.0, 0.0),
        hover: None,
        pressed: None,
        drag: None,
        repeat: None,
        hold: None,
        popup: None,
        mode_menu: None,
        fn_armed: false,
        split_tail: false,
        resize_tap_at: None,
        cursor_slide: None,
        backspace_slide: None,
        auto_shown: false,
        below_menu: false,
        auto_hide: None,
        auto_show_pending: None,
        clipboard: None,
        clipboard_timer: None,
        clip_menu: None,
        clip_scroll: 0.0,
        clip_down: None,
        clipboard_hold: None,
        clipboard_held: false,
        tx: tx.clone(),
        tablet_mode: false,
        vkb_visible: false,
        vkb_shown: false,
        activate_serial: 0,
        will_show_pending: None,
        will_show_answer: None,
        will_show: None,
        last_commit_ask: None,
        own_output_at: None,
        keymap: None,
        group: 0,
        sink: Sink::new(if keyboard { Keys::new(fake_input) } else { Keys::disabled() }),
        rows: App::alpha_rows(&config, false, false),
        alpha: App::alpha_rows(&config, false, false),
        panes: std::collections::HashMap::new(),
        pane_active: None,
        pane_name: "symbols".to_string(),
        field_purpose: 0,
        adaptive_off: false,
        pane_lock: false,
        lock_pane: "numpad".to_string(),
        adaptive_size: None,
        emoji_recent: {
            let mut recents: Vec<String> = std::fs::read_to_string(crate::config::data_dir().join("emoji-recent.txt"))
                .map(|text| text.split_whitespace().map(String::from).take(EMOJI_RECENT_MAX).collect())
                .unwrap_or_default();
            // The 🕘 section starts with the usual suspects filling it
            // out; your own picks top the list and push them out.
            for seed in "😂 ❤️ 🤣 😊 😍 🙏 💕 😭 😘 👍 😅 👏 🔥 ✨ 🎉 💯 🤔 😎 🥺 🙌 💀 🤷 👀 🥹 ✅ ⭐ 🎶 🌹 ☀️ 🍀 🌍".split_whitespace()
            {
                if recents.len() >= 30 {
                    break;
                }
                if !recents.iter().any(|e| e == seed) {
                    recents.push(seed.to_string());
                }
            }
            recents
        },
        emoji_grid: Vec::new(),
        emoji_offsets: Vec::new(),
        emoji_total: 0.0,
        emoji_cats: Vec::new(),
        emoji_scroll: 0.0,
        rail_scroll: 0.0,
        press_at: (0.0, 0.0),
        press_typed: None,
        icons: Icons::new(),
        typing: {
            let mut typing = Typing::new();
            typing.set_tap_mode(config.modifier_tap == ModifierTap::Toggle);
            typing.set_tap_modifiers(layout::tap_modifiers(&config.tap_modifiers));
            typing.set_caps_window(config.caps_double_tap_ms);
            typing.set_auto_caps(config.auto_caps);
            typing.set_double_space(config.double_space_period);
            typing.set_altcodes(config.altcodes);
            typing
        },
        predictor,
        suggestions: vec![None; SUGGESTION_SLOTS],
        undo_slots: None,
        config,
        feedback,
        tray,
        renderer: Renderer::new(),
        hits: Vec::new(),
        region_split: false,
        region_overlay: false,
        region_area: None,
        tutorial: None,
        tutorial_press: None,
        tutorial_want: false,
        tutorial_seen: crate::config::greeter() || crate::config::data_dir().join("tutorial-seen").exists(),
        system_dark: true,
        system_colors: if matches!(mode, Mode::Render { theme: ThemeChoice::SystemColors, .. }) { kde::system_colors_now() } else { None },
        exit: false,
    };
    let force_visible = match mode {
        Mode::Keyboard { force_visible } => force_visible,
        Mode::Render { path, word, .. } => return render_to_file(&mut app, &mut event_loop, &path, &word),
    };
    if force_visible || app.config.start_visible {
        app.show();
    }
    if !app.sink.keys_available() {
        // KWin didn't offer fake input (an old KWin without the desktop-file
        // entry, or another compositor) and there's no udev rule. Text still
        // works through the input method, but Enter, Backspace and the rest
        // silently wouldn't, and the log is somewhere nobody looks.
        kde::alert(
            "NebulaKeys can't send key presses",
            "KWin didn't allow its fake-input protocol and /dev/uinput isn't accessible, so Enter, Backspace, arrows, Tab, Esc and shortcuts won't work. In the NebulaKeys folder, run: ./install/install.sh --udev. The keys work right after, without logging out.",
        );
    }

    while !app.exit {
        if let Err(err) = event_loop.dispatch(None, &mut app) {
            eprintln!("nebulakeys: event loop error: {err}");
            break;
        }
        if app.config_dirty && app.drag.is_none() {
            app.config.save();
            app.config_dirty = false;
        }
        if app.dirty && !app.frame_pending {
            app.draw();
        }
        let _ = app.conn.flush();
    }
    app.predictor.save();
    app.config.save();
    true
}

fn render_to_file(app: &mut App, event_loop: &mut EventLoop<App>, path: &str, word: &str) -> bool {
    // Wait for the compositor to send the keymap (labels come from it).
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.keymap.is_none() && Instant::now() < deadline {
        if event_loop.dispatch(Some(Duration::from_millis(50)), app).is_err() {
            break;
        }
    }
    if app.keymap.is_none() {
        eprintln!("nebulakeys: no keymap received; can't render labels");
        return false;
    }
    app.config.width = 1000;
    app.config.height = layout::proportional_height(1000.0, app.config.function_row, app.config.split).round() as u32;
    app.typing.set_word(word);
    app.update_suggestions();
    // NK_TOUR_STEP=N renders the tour's card N — for docs screenshots.
    if let Ok(step) = std::env::var("NK_TOUR_STEP") {
        app.tutorial = step.parse().ok();
        app.layout_hits();
        app.tutorial_skip_missing();
    }
    let (pw, ph) = app.buffer_size(1.0);
    let Some(mut pixmap) = Pixmap::new(pw as u32, ph as u32) else { return false };
    app.paint(&mut pixmap.as_mut(), 1.0);
    match pixmap.save_png(path) {
        Ok(()) => {
            eprintln!("nebulakeys: wrote {path} ({}x{})", app.config.width, app.config.height);
            true
        }
        Err(err) => {
            eprintln!("nebulakeys: could not write {path}: {err}");
            false
        }
    }
}

// ---------------------------------------------------------------- behaviour

impl App {
    fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Toggle => {
                if self.shown() {
                    self.hide();
                } else {
                    self.show();
                }
            }
            Msg::Show => self.show(),
            Msg::Hide => self.hide(),
            Msg::Tutorial => {
                // The settings page's Replay button. Hidden: the show's
                // layout picks the flag up once hits exist; locked: the
                // flag waits out the lock screen.
                if self.shown() && !self.locked() {
                    self.start_tutorial();
                } else {
                    self.tutorial_want = true;
                    self.show();
                }
            }
            Msg::Quit => self.exit = true,
            Msg::ForgetLearned => {
                // A word typed before Forget must not return in a new pair.
                self.reset_field();
                if let Err(err) = self.predictor.forget() {
                    kde::alert(
                        "NebulaKeys couldn't forget everything",
                        format!("It couldn't clear {err}. It will try again the next time it saves."),
                    );
                }
                self.update_suggestions();
            }
            Msg::SystemDark(dark) => {
                self.system_dark = dark;
                self.dirty = true;
            }
            Msg::SystemColors(palette) => {
                self.system_colors = palette;
                self.dirty = true;
            }
            Msg::Shortcuts { mask, hints } => {
                if mask == self.shortcut_mask {
                    self.shortcut_hints = hints;
                    self.shortcut_ready = true;
                    self.dirty = true;
                }
            }
            Msg::Clipboard(text) => {
                self.clipboard = (!text.trim().is_empty()).then(|| (text, Instant::now()));
                self.arm_clipboard_timer();
                self.dirty = true;
            }
            Msg::ClipboardMenu(items) => {
                // Empty history still opens the box — a "Clipboard is
                // empty" note row in place of the items (see the
                // layout), with nothing pasteable in it.
                self.clip_menu = Some(items);
                self.clip_scroll = 0.0;
                self.clip_down = None;
                self.dirty = true;
            }
            Msg::TabletMode(on) => {
                self.tablet_mode = on;
                if !self.auto_show_allowed() {
                    self.cancel_auto_hide();
                    self.cancel_auto_show();
                }
            }
            Msg::VkbState { mode, visible } => {
                let was = self.vkb_visible;
                self.vkb_visible = visible;
                if visible && !was && !self.locked() && !self.shown() && mode != VKB_MODE_NEVER {
                    // KWin asked for the virtual keyboard itself (its
                    // Virtual Keyboard button, or a forceActivate call):
                    // an explicit request, so show whatever auto-show says.
                    let start_visible = self.config.start_visible;
                    self.show();
                    self.config.start_visible = start_visible;
                    self.vkb_shown = true;
                } else if !visible && was && self.vkb_shown {
                    self.vkb_shown = false;
                    let start_visible = self.config.start_visible;
                    self.hide();
                    self.config.start_visible = start_visible;
                }
            }
            Msg::WillShowOnActive { serial, show } => {
                if self.will_show_pending == Some(serial) {
                    self.will_show_pending = None;
                    self.will_show_answer = show;
                    // Unanswered (no KWin, an old version): a normal focus,
                    // which auto-show's own policy still decides. KWin
                    // answers `false` for date/time fields — it has no
                    // keyboard for them — but our pad handles them: the
                    // purpose itself decided the show (Notice::Sensitive),
                    // so the answer can't take it back.
                    self.will_show = Some(if matches!(self.field_purpose, 9..=11) { true } else { show.unwrap_or(true) });
                    if show == Some(false) && self.shown() && !self.locked() && self.auto_shown {
                        // KWin doesn't want the keyboard for the last input —
                        // a mouse or a physical keyboard was used, like typing
                        // on a real keyboard: close it — but only a keyboard
                        // auto-show opened; one opened on purpose stays until
                        // the user closes it.
                        let start_visible = self.config.start_visible;
                        self.hide();
                        self.config.start_visible = start_visible;
                    } else if self.will_show == Some(true) && self.tablet_gate() && (show == Some(true) || self.config.auto_show) {
                        self.queue_auto_show();
                    }
                }
            }
            Msg::Reload => {
                let saved = Config::load();
                let pairing_changed = self.config.suggestions != saved.suggestions || self.config.learning != saved.learning;
                // The floating split needs a different surface shape —
                // output-wide, bottom-anchored — so a split-only flip is a
                // "mode change" for the surface too.
                let mode_changed = self.config.mode != saved.mode || self.config.split != saved.split;
                // What a settings page can change; the app keeps owning
                // position, size and start_visible while it runs.
                self.config.theme = saved.theme;
                self.config.suggestions = saved.suggestions;
                self.config.learning = saved.learning;
                self.config.function_row = saved.function_row;
                self.config.auto_show = saved.auto_show;
                self.config.auto_show_tablet_only = saved.auto_show_tablet_only;
                self.config.opacity = saved.opacity;
                self.config.modifier_tap = saved.modifier_tap;
                self.config.hold_alternates = saved.hold_alternates;
                self.config.symbol_hints = saved.symbol_hints;
                self.config.symbols_enabled = saved.symbols_enabled;
                self.config.symbols_preset = saved.symbols_preset;
                self.config.arrow_nav = saved.arrow_nav;
                self.config.key_preview = saved.key_preview;
                self.config.auto_caps = saved.auto_caps;
                self.config.double_space_period = saved.double_space_period;
                self.config.punct_hold = saved.punct_hold;
                self.config.altcodes = saved.altcodes;
                self.config.spacebar_cursor = saved.spacebar_cursor;
                self.config.key_repeat_delay = saved.key_repeat_delay;
                self.config.key_repeat_interval = saved.key_repeat_interval;
                self.config.backspace_swipe = saved.backspace_swipe;
                self.config.key_sound = saved.key_sound;
                self.config.key_sound_volume = saved.key_sound_volume;
                self.config.key_vibrate = saved.key_vibrate;
                self.config.key_vibrate_ms = saved.key_vibrate_ms;
                self.config.tap_modifiers = saved.tap_modifiers;
                self.config.caps_double_tap_ms = saved.caps_double_tap_ms;
                self.config.swipe_deadzone = saved.swipe_deadzone;
                self.config.backspace_swipe_distance = saved.backspace_swipe_distance;
                self.config.spacebar_accel = saved.spacebar_accel;
                self.config.spacebar_accel_level = saved.spacebar_accel_level;
                self.config.function_row_mode = saved.function_row_mode;
                self.config.function_row_keys = saved.function_row_keys;
                self.config.adaptive_layouts = saved.adaptive_layouts;
                self.config.split = saved.split;
                self.config.split_gap = saved.split_gap;
                self.config.mode = saved.mode;
                self.config.dock_layout = saved.dock_layout;
                // Rebuilt: it holds open devices and the click's volume.
                self.feedback = Feedback::new(saved.key_sound, saved.key_sound_volume, saved.key_vibrate, saved.key_vibrate_ms);
                self.typing.set_tap_mode(saved.modifier_tap == ModifierTap::Toggle);
                self.typing.set_tap_modifiers(layout::tap_modifiers(&self.config.tap_modifiers));
                self.typing.set_caps_window(saved.caps_double_tap_ms);
                self.typing.set_auto_caps(saved.auto_caps);
                self.typing.set_double_space(saved.double_space_period);
                self.typing.set_altcodes(saved.altcodes);
                self.predictor.set_use_learned(saved.learning);
                if pairing_changed {
                    // A word typed before the switch mustn't pair with one after it.
                    self.reset_field();
                }
                if !self.config.auto_show {
                    self.auto_shown = false;
                    self.cancel_auto_hide();
                    self.cancel_auto_show();
                }
                // A disabled pane drops even while it's up; a preset switch
                // re-reads the file so user edits land too.
                if !self.config.symbols_enabled {
                    self.typing.set_symbols(false);
                }
                self.panes.clear();
                self.pane_name = self.preset_pane();
                self.refresh_rows();
                self.sync_layout();
                // A mode/split switch remakes the surface in the new shape.
                if mode_changed && self.shown() && !self.locked() {
                    self.hide();
                    self.show();
                }
                self.update_suggestions();
                self.dirty = true;
                self.update_tray();
            }
            Msg::ScreenLocked(true) => self.show_on_lock_screen(),
            Msg::ScreenLocked(false) => self.leave_lock_screen(),
            // The overlay layer keeps the keyboard above Kickoff and
            // fullscreen windows, but also above the tray menu. Drop it to
            // the top layer while the menu is open; ksni doesn't say when the
            // menu closes, so it goes back up on the next click or tap on it.
            // Not on hover: KWin doesn't grab the pointer for the menu, so
            // passing over the keyboard would cover the open menu again.
            Msg::TrayMenuOpened => {
                if let Some(layer) = &self.layer {
                    layer.set_layer(Layer::Top);
                    layer.commit();
                    self.below_menu = true;
                }
            }
            Msg::Group(group) => {
                self.group = group;
                if let Some(km) = self.keymap.as_mut() {
                    km.set_group(group);
                }
                self.refresh_rows();
                self.dirty = true;
            }
        }
    }

    /// The letter pane's rows for the config: the base layout, with the
    /// `media` row swapped in for F1–F12 when that's the function row mode.
    fn alpha_rows(config: &Config, iso: bool, altgr: bool) -> layout::Layout {
        let mut alpha = layout::rows(iso, altgr, config.symbols_enabled);
        if config.function_row_mode == "media" {
            alpha.rows[0] = layout::media_row(&config.function_row_keys);
        }
        alpha
    }

    /// Rebuilds the rows for the active layout: with the ISO key left of Z
    /// and right Alt only when that layout needs them.
    fn refresh_rows(&mut self) {
        let iso = self.keymap.as_mut().is_some_and(|km| km.needs_iso_key());
        let altgr = self.keymap.as_ref().is_some_and(|km| km.level3_code() == Some(layout::MOD_ALT_R));
        let rows = Self::alpha_rows(&self.config, iso, altgr);
        if rows != self.alpha {
            // Cancel before dropping modifiers that the new layout lacks.
            self.touch_cancel();
            self.alpha = rows;
            if self.pane_active.is_none() {
                self.rows = self.alpha.clone();
                // The rebuild put the mode row at index 0; `layout_hits`
                // re-arms the F-row swap if Fn is still on.
                self.fn_armed = false;
                self.split_tail = false;
            }
            self.hover = None;
            self.pressed = None;
            self.stop_repeat();
            self.dirty = true;
        }
        // A modifier whose key just disappeared would stay held with no way
        // to turn it off (AltGr locked on German, then a switch to US).
        let rows = &self.rows;
        self.typing.drop_mods(|code| rows.iter().flatten().any(|k| k.code == code));
    }

    /// The surface the keyboard is drawn on: the floating layer surface,
    /// the docked panel, or the lock-screen panel while the screen is locked.
    fn surface(&self) -> Option<wl_surface::WlSurface> {
        match &self.lock_panel {
            Some((surface, _)) => Some(surface.clone()),
            None => self.dock.as_ref().map(|(surface, _)| surface.clone()).or_else(|| self.layer.as_ref().map(|l| l.wl_surface().clone())),
        }
    }

    /// `mode = docked` and KWin offers the input-panel protocol — the
    /// keyboard docks at the bottom like the lock-screen one.
    fn docked(&self) -> bool {
        self.config.mode == "docked" && self.input_panel.is_some()
    }

    /// The keyboard is up — floating or docked.
    fn shown(&self) -> bool {
        self.layer.is_some() || self.dock.is_some()
    }

    fn locked(&self) -> bool {
        self.screen_locked
    }

    /// The size the keyboard is drawn at, in surface units.
    fn size(&self) -> (u32, u32) {
        if self.locked() {
            self.lock_size
        } else if let Some(size) = self.adaptive_size {
            size
        } else if self.docked() || self.floating_split() {
            // The dock (and the floating split, same shape) spans its
            // output edge to edge; the key area centres inside it at the
            // configured width.
            (self.output_size().map(|(w, _)| w.max(MIN_W as i32) as u32).unwrap_or(self.config.width), self.config.height)
        } else {
            (self.config.width, self.config.height)
        }
    }

    /// Where the key layout sits inside the surface, as `(x, width)`:
    /// on an unsplit `centered` dock, a `dock_width`-wide column nudged
    /// by `dock_x`; the whole surface floating, on a split dock and on
    /// a `full` dock.
    fn key_area(&self) -> (f32, f32) {
        let (w, _) = self.size();
        if self.docked() && !self.locked() && !self.config.split && self.config.dock_layout != "full" {
            // A pane narrower than the letter layout takes its share of
            // the key area — the pad keeps letter-size keys, centred.
            let pane_units: f32 = self.rows.iter().map(|row| row.iter().map(|k| k.width).sum::<f32>()).fold(0.0f32, f32::max);
            let kw = (self.config.dock_width as f32 * (pane_units / layout::UNITS).clamp(0.0, 1.0))
                .clamp(MIN_W as f32, (w as f32 - 2.0 * layout::PAD).max(MIN_W as f32));
            let center = ((w as f32 - kw) / 2.0).max(layout::PAD);
            let kx = (center + self.config.dock_x as f32).clamp(layout::PAD, (w as f32 - kw - layout::PAD).max(layout::PAD));
            (kx, kw)
        } else {
            (0.0, w as f32)
        }
    }

    /// Thumb clusters at the surface edges — a docked shape (opaque, the
    /// space pushed up), a floating shape (transparent middle, an
    /// overlay) or the lock screen's panel. Panes stay whole.
    fn split_active(&self) -> bool {
        self.config.split && self.pane_active.is_none()
    }

    /// The floating split: the output-wide bottom band's left and right
    /// thumb clusters, transparent between — docked's shape without the
    /// dock.
    fn floating_split(&self) -> bool {
        self.split_active() && !self.docked() && !self.locked()
    }

    /// The lock screen's password field sits a little below the middle, and
    /// KWin puts the keyboard at the bottom: keep it to the bottom third of
    /// the screen, with the same shape.
    fn size_for_lock_screen(&self, output: &wl_output::WlOutput) -> (u32, u32) {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let Some((ow, oh)) = self.output_state.info(output).and_then(|i| i.logical_size) else {
            return (self.config.width, self.config.height);
        };
        let f = (ow as f32 / w).min(oh as f32 * LOCK_SCREEN_HEIGHT / h).min(1.0);
        (((w * f).floor() as u32).max(MIN_W), ((h * f).floor() as u32).max(MIN_H))
    }

    /// The screen locked: hide the floating keyboard and offer the keyboard
    /// to KWin as an input-method panel, which it shows over the lock screen
    /// when the password field asks for it (a touch, or the lock screen's
    /// Virtual Keyboard button). KWin places it at the bottom, centred.
    /// Whether the floating keyboard comes back afterwards is
    /// `config.start_visible`, which nothing here changes.
    fn show_on_lock_screen(&mut self) {
        if self.input_panel.is_none() || self.locked() {
            return;
        }
        // Read before hide(), which forgets the panel's output.
        let Some(output) = self.panel_output.clone().or_else(|| self.output_state.outputs().next()) else { return };
        let start_visible = self.config.start_visible;
        self.hide();
        self.config.start_visible = start_visible;
        self.screen_locked = true;
        self.create_lock_panel(output);
    }

    fn create_lock_panel(&mut self, output: wl_output::WlOutput) {
        let Some(input_panel) = self.input_panel.clone() else { return };
        self.lock_size = self.size_for_lock_screen(&output);
        let surface = self.compositor.create_surface(&self.qh);
        if let (Some(manager), Some(viewporter)) = (&self.fractional_manager, &self.viewporter) {
            self.fractional = Some((
                manager.get_fractional_scale(&surface, &self.qh, ProtocolData),
                viewporter.get_viewport(&surface, &self.qh, ProtocolData),
            ));
        }
        let panel = input_panel.get_input_panel_surface(&surface, &self.qh, ProtocolData);
        panel.set_toplevel(&output, zwp_input_panel_surface_v1::Position::CenterBottom as u32);
        self.lock_panel = Some((surface, panel));
        self.lock_output = Some(output);
        // An input panel gets no configure: its size is ours to choose.
        self.configured = true;
        self.frame_pending = false;
        self.dirty = true;
    }

    fn drop_lock_panel(&mut self) {
        self.lock_output = None;
        let Some((surface, _panel)) = self.lock_panel.take() else { return };
        self.touch_cancel();
        self.stop_repeat();
        self.drag = None;
        self.pressed = None;
        self.hover = None;
        self.drop_fractional();
        // input_panel_surface has no destructor; destroying the surface ends it.
        surface.destroy();
        self.panel_output = None;
        self.pool = None;
        self.configured = false;
        self.frame_pending = false;
    }

    /// The screen unlocked: remove the lock-screen panel and bring the
    /// floating keyboard back if it was showing, or if auto-show is on and a
    /// text field already has focus (its activate can arrive before the
    /// unlock does, and was ignored while locked).
    fn leave_lock_screen(&mut self) {
        if !self.locked() {
            return;
        }
        self.drop_lock_panel();
        self.screen_locked = false;
        let start_visible = self.config.start_visible;
        if start_visible {
            self.show();
        } else if self.auto_show_allowed() && self.sink.in_field() && self.will_show != Some(false) {
            self.show();
            self.auto_shown = true;
        }
        self.config.start_visible = start_visible;
    }

    fn show(&mut self) {
        if self.locked() {
            // Shown once the screen unlocks.
            self.config.start_visible = true;
            self.config_dirty = true;
            return;
        }
        // Opened on purpose, so it stays open when the field loses focus,
        // even if a text field opened it first. Auto-show marks its own
        // opens as auto-shown after this.
        self.auto_shown = false;
        self.cancel_auto_hide();
        if self.shown() {
            if !self.config.start_visible {
                self.config.start_visible = true;
                self.config_dirty = true;
            }
            return;
        }
        self.fit_to_output();
        if self.docked() {
            // Same machinery as the lock-screen panel: KWin docks it at
            // the bottom and slides windows up for it.
            let Some(output) = self.panel_output.clone().or_else(|| self.output_state.outputs().next()) else { return };
            self.create_dock_panel(output);
        } else {
            let surface = self.compositor.create_surface(&self.qh);
            if let (Some(manager), Some(viewporter)) = (&self.fractional_manager, &self.viewporter) {
                self.fractional = Some((
                    manager.get_fractional_scale(&surface, &self.qh, ProtocolData),
                    viewporter.get_viewport(&surface, &self.qh, ProtocolData),
                ));
            }
            let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Overlay, Some("nebulakeys"), None);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            let (w, h) = self.size();
            if self.floating_split() {
                // Pinned to the output's bottom edge, edge to edge — the
                // anchor holds the bottom down on any height, no margin
                // math; config.x/y keep the floating position.
                layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT);
                layer.set_margin(0, 0, 0, 0);
            } else {
                layer.set_anchor(Anchor::TOP | Anchor::LEFT);
                layer.set_margin(self.config.y, 0, 0, self.config.x);
            }
            layer.set_size(w, h);
            layer.commit();
            self.layer = Some(layer);
            self.configured = false;
        }
        self.region_split = false;
        self.region_overlay = false;
        self.region_area = None;
        self.below_menu = false;
        self.frame_pending = false;
        // Saved right after this event: at logout KWin terminates the process,
        // and a hide followed by a show would leave the saved config saying hidden.
        self.config.start_visible = true;
        self.config_dirty = true;
        // First open ever: queue the tour — it starts once the new
        // surface's hits exist (layout_hits picks the flag up).
        if !self.tutorial_seen {
            self.tutorial_want = true;
        }
        self.update_tray();
    }

    /// The docked keyboard: an input-method panel at the bottom — KWin
    /// centres it there and treats its size as occupied space, like the
    /// lock-screen panel. No configure event arrives: the size is ours.
    fn create_dock_panel(&mut self, output: wl_output::WlOutput) {
        let Some(input_panel) = self.input_panel.clone() else { return };
        let surface = self.compositor.create_surface(&self.qh);
        if let (Some(manager), Some(viewporter)) = (&self.fractional_manager, &self.viewporter) {
            self.fractional = Some((
                manager.get_fractional_scale(&surface, &self.qh, ProtocolData),
                viewporter.get_viewport(&surface, &self.qh, ProtocolData),
            ));
        }
        let panel = input_panel.get_input_panel_surface(&surface, &self.qh, ProtocolData);
        panel.set_toplevel(&output, zwp_input_panel_surface_v1::Position::CenterBottom as u32);
        self.panel_output = Some(output);
        self.dock = Some((surface, panel));
        self.configured = true;
        self.frame_pending = false;
        self.dirty = true;
    }

    /// Back on the overlay layer after the tray menu (see `Msg::TrayMenuOpened`).
    fn above_menu_again(&mut self) {
        if std::mem::take(&mut self.below_menu)
            && let Some(layer) = &self.layer
        {
            layer.set_layer(Layer::Overlay);
            layer.commit();
        }
    }

    /// Destroy the per-surface scaling objects (before the surface goes).
    fn drop_fractional(&mut self) {
        if let Some((fractional, viewport)) = self.fractional.take() {
            fractional.destroy();
            viewport.destroy();
        }
    }

    fn hide(&mut self) {
        self.auto_shown = false;
        self.vkb_shown = false;
        self.cancel_auto_hide();
        self.cancel_auto_show();
        // A closed keyboard reopens fresh: letters, no armed, held or
        // locked modifiers left on — unless the numpad's manual lock is
        // on; that pane is the point of the lock, so it comes back too.
        self.typing.clear_mods();
        for code in self.typing.mods().active() {
            self.typing.mods_mut().release(code);
        }
        self.typing.set_symbols(self.pane_lock);
        self.typing.alt_reset();
        self.emoji_scroll = 0.0;
        self.rail_scroll = 0.0;
        self.popup = None;
        // A hidden keyboard drops the tour; hiding counts as having
        // seen it rather than restarting it on the next show.
        if self.tutorial.is_some() {
            self.tutorial_finish();
        }
        self.sync_layout();
        if self.locked() {
            // Stays hidden once the screen unlocks.
            self.config.start_visible = false;
            self.config_dirty = true;
            return;
        }
        if !self.shown() {
            return;
        }
        self.touch_cancel();
        self.stop_repeat();
        self.drag = None;
        self.pressed = None;
        self.hover = None;
        self.drop_fractional();
        self.layer = None;
        // input_panel_surface has no destructor; destroying the surface ends it.
        if let Some((surface, _panel)) = self.dock.take() {
            surface.destroy();
        }
        self.region_split = false;
        self.region_overlay = false;
        self.region_area = None;
        self.panel_output = None;
        self.pool = None;
        self.configured = false;
        self.frame_pending = false;
        self.config.start_visible = false;
        self.config_dirty = true;
        self.predictor.save();
        self.update_tray();
    }

    /// auto-show's gates that don't wait on KWin: the master switch and
    /// (when on) the tablet-mode policy.
    /// "Only in tablet mode" — honored literally: on a machine that can
    /// never be in tablet mode, picking it means never auto-showing.
    fn tablet_gate(&self) -> bool {
        !self.config.auto_show_tablet_only || self.tablet_mode
    }

    /// Whether a focus may pop the keyboard up.
    fn auto_show_allowed(&self) -> bool {
        self.config.auto_show && self.tablet_gate()
    }

    /// A text field got focus. Ask KWin whether it would show a virtual
    /// keyboard for this focus: the answer (Msg::WillShowOnActive) opens the
    /// keyboard when KWin is asking for it — touch or stylus, also a re-tap
    /// on a field that still has focus — or, when auto-show is on, for any
    /// focus. A field that loses focus and another that gains it right after
    /// (moving between fields, or inside Kickoff) cancel the pending hide.
    fn field_focused(&mut self) {
        if self.locked() {
            return;
        }
        self.cancel_auto_hide();
        self.cancel_auto_show();
        // Ask even while open: a focus that KWin wouldn't show the
        // keyboard for — a mouse click, or typing on a real keyboard —
        // is answered `false`, which closes it if auto-show opened it
        // (and the dock releases the space it pushed windows up for).
        self.activate_serial += 1;
        self.will_show_pending = Some(self.activate_serial);
        self.will_show_answer = None;
        if !self.shown() {
            self.will_show = None;
        }
        kde::ask_will_show_on_active(self.tx.clone(), self.activate_serial);
    }

    /// KWin pushed the field's state (a `commit_state` on the context).
    /// Input the field gets without a new Activate reaches us only as this
    /// push: a tap on a field that already has focus (KWin stays silent
    /// about it — the context stays active), or a key from a physical
    /// keyboard. While the keyboard is closed a push may be a re-tap; while
    /// it's open it may be physical typing. Either way KWin knows what the
    /// last input was, so ask it — the answer shows or hides accordingly.
    /// A push echoing what we just sent means nothing.
    ///
    /// Unlike `field_focused`, the earlier answer is left in place: an
    /// Activate is always followed by such a push, and clearing it here
    /// would drop a show already queued for that focus.
    fn field_state_committed(&mut self) {
        let asked_lately = self.last_commit_ask.is_some_and(|t| t.elapsed() < COMMIT_ASK_INTERVAL);
        let echo = self.own_output_at.is_some_and(|t| t.elapsed() < OWN_ECHO_WINDOW);
        if self.locked() || self.will_show_pending.is_some() || asked_lately || echo {
            return;
        }
        self.last_commit_ask = Some(Instant::now());
        self.activate_serial += 1;
        self.will_show_pending = Some(self.activate_serial);
        kde::ask_will_show_on_active(self.tx.clone(), self.activate_serial);
    }

    /// The focus survived a moment: some apps report a field as focused and
    /// then, a few milliseconds later, not (System Monitor when its window
    /// gets focus back), which would flash the keyboard.
    fn queue_auto_show(&mut self) {
        self.cancel_auto_show();
        let timer = Timer::from_duration(AUTO_SHOW_DELAY);
        self.auto_show_pending = self
            .loop_handle
            .insert_source(timer, |_, _, app: &mut App| {
                app.auto_show_pending = None;
                let requested = app.will_show_answer == Some(true);
                if !app.locked()
                    && !app.shown()
                    && app.sink.in_field()
                    && app.will_show == Some(true)
                    && app.tablet_gate()
                    && (requested || app.config.auto_show)
                {
                    // Auto-show doesn't change whether the keyboard shows at login.
                    let start_visible = app.config.start_visible;
                    app.show();
                    app.config.start_visible = start_visible;
                    app.auto_shown = true;
                }
                TimeoutAction::Drop
            })
            .ok();
    }

    fn cancel_auto_show(&mut self) {
        self.will_show_pending = None;
        if let Some(token) = self.auto_show_pending.take() {
            self.loop_handle.remove(token);
        }
    }

    /// A text field lost focus: hide the keyboard soon, if auto-show opened it.
    fn field_unfocused(&mut self) {
        self.cancel_auto_show();
        self.will_show_answer = None;
        self.will_show = None;
        // A tap off the keyboard moved focus: the switcher goes too,
        // and the tour counts as seen rather than resuming mid-card.
        self.clip_down = None;
        if self.mode_menu.take().is_some() || self.clip_menu.take().is_some() {
            self.dirty = true;
        }
        if self.tutorial.is_some() {
            self.tutorial_finish();
        }
        if !self.auto_shown || self.auto_hide.is_some() {
            return;
        }
        let timer = Timer::from_duration(AUTO_HIDE_DELAY);
        self.auto_hide = self
            .loop_handle
            .insert_source(timer, |_, _, app: &mut App| {
                app.auto_hide = None;
                if app.auto_shown && !app.sink.in_field() {
                    let start_visible = app.config.start_visible;
                    app.hide();
                    app.config.start_visible = start_visible;
                }
                TimeoutAction::Drop
            })
            .ok();
    }

    /// The paste chip's stay starts over on every copy: re-arm the
    /// timer that takes it down.
    fn arm_clipboard_timer(&mut self) {
        self.cancel_clipboard_timer();
        if self.clipboard.is_none() {
            return;
        }
        self.clipboard_timer = self
            .loop_handle
            .insert_source(Timer::from_duration(CLIPBOARD_TTL), |_, _, app: &mut App| {
                app.clipboard_timer = None;
                if app.clipboard.as_ref().is_some_and(|(_, at)| at.elapsed() >= CLIPBOARD_TTL) {
                    app.clipboard = None;
                    app.dirty = true;
                }
                TimeoutAction::Drop
            })
            .ok();
    }

    fn cancel_clipboard_timer(&mut self) {
        if let Some(token) = self.clipboard_timer.take() {
            self.loop_handle.remove(token);
        }
    }

    /// The strip's paste chip, while the copy is fresh. The centre
    /// slot's tap pastes it; the altcode preview keeps the spot during
    /// a run. Not on the lock screen — the copied text would show to
    /// anyone there.
    fn clipboard_chip(&self) -> Option<&str> {
        let (text, at) = self.clipboard.as_ref()?;
        (at.elapsed() < CLIPBOARD_TTL && !self.locked()).then_some(text.as_str())
    }

    fn cancel_auto_hide(&mut self) {
        if let Some(token) = self.auto_hide.take() {
            self.loop_handle.remove(token);
        }
    }

    fn update_tray(&self) {
        if let Some(tray) = &self.tray {
            let visible = self.shown();
            // ksni's blocking update() waits for the D-Bus round-trip; don't
            // stall the Wayland event loop on it.
            let tray = tray.clone();
            std::thread::spawn(move || {
                tray.update(move |t| {
                    t.visible = visible;
                });
            });
        }
    }

    /// The focused field changed under us: drop the word and any pending dead key.
    fn reset_field(&mut self) {
        self.unconfirmed.clear();
        let out = self.typing.field_reset(self.keymap.as_mut());
        self.send(out);
    }

    /// Whether to record a finished word. Only while suggestions and
    /// learning are both on (an empty strip shouldn't keep recording), and
    /// only in a text field that said what kind it is and reports its text:
    /// anywhere else a password can't be told apart, such as one typed at a
    /// terminal's sudo prompt. Never on the lock screen.
    fn recording(&self) -> bool {
        self.config.suggestions && self.config.learning && self.sink.field_learnable() && !self.locked()
    }

    /// Send what a click typed, then refresh the suggestions.
    fn send(&mut self, outputs: Vec<Output>) {
        self.send_impl(outputs, true)
    }

    /// `send` without the key tick: for output held back from a press that
    /// already ticked — a deferred tap, or its popup pick.
    fn send_quiet(&mut self, outputs: Vec<Output>) {
        self.send_impl(outputs, false)
    }

    fn send_impl(&mut self, outputs: Vec<Output>, tick: bool) {
        // A repeat, popup pick, or undo has no key press of its own to tick.
        if tick && outputs.iter().any(|o| matches!(o, Output::Text(_) | Output::Key { .. } | Output::Replace { .. } | Output::Action(_))) {
            self.feedback.tick();
        }
        // An emoji typed on the emoji pane tops the 🕘 recents.
        if self.pane_active.as_deref() == Some("emoji") {
            for output in &outputs {
                if let Output::Text(text) = output {
                    self.record_emoji(text);
                }
            }
        }
        for output in outputs {
            match output {
                Output::Learn(_) | Output::LearnPair(..) => {
                    if self.recording() {
                        self.unconfirmed.hold(output);
                        // Before anything sent after it.
                        self.confirm_learning(false);
                    }
                }
                // A media row action: it runs here, the field sees nothing.
                Output::Action(action) => self.run_action(action),
                output => {
                    self.own_output_at = Some(Instant::now());
                    let deleted = if let Output::Replace { delete, .. } = &output { delete.clone() } else { String::new() };
                    if self.sink.send(output, self.keymap.as_mut()) == Sent::Cancelled {
                        dlog(format!("send: replacement cancelled: {}", self.sink.replace_blocked(&deleted)));
                        // The cursor moved off the word the suggestion was
                        // for: start afresh where it is now.
                        let out = self.typing.field_reset(self.keymap.as_mut());
                        self.send(out);
                        return;
                    }
                }
            }
        }
        self.update_suggestions();
    }

    /// A media row `cmd:`/`url:`/`app:` entry fires here — the key's
    /// output is `Output::Action`, and nothing goes to the field.
    fn run_action(&mut self, action: Action) {
        match action {
            // A `key:name|icon` entry: the code still taps through uinput.
            Action::Key { code, .. } => {
                self.sink.send(Output::Key { code, held: vec![] }, self.keymap.as_mut());
            }
            Action::Shell { cmd, .. } => kde::spawn_command(&cmd),
            Action::Open { url, .. } => kde::spawn_open(&url),
            Action::Launch { id, .. } => kde::spawn_app(&id),
        }
    }

    /// Learn the finished words that their field shows right before the
    /// cursor: in its last report, with what we committed since, if that
    /// report showed the complete word (see `sink::field_shows`).
    /// A replacement, or a next word accepted with nothing typed, waits for a
    /// later report. Held learning is dropped when the field changes or
    /// another word is finished. `reported`: the field just reported its text.
    fn confirm_learning(&mut self, reported: bool) {
        if self.sink.text_uncertain() {
            return;
        }
        if !self.recording() {
            self.unconfirmed.clear();
            return;
        }
        for learning in self.unconfirmed.confirmed(|words| self.sink.shows_words(words, reported)) {
            match learning {
                Output::Learn(word) => self.predictor.learn(&word),
                Output::LearnPair(previous, word) => self.predictor.learn_pair(&previous, &word),
                _ => continue,
            }
            self.schedule_learned_save();
        }
    }

    /// Save learned words a few seconds after a change. They used to be saved
    /// only on hide and on a clean exit, so words learned before the process
    /// was terminated (as KWin does at logout) were lost.
    fn schedule_learned_save(&mut self) {
        if self.learned_save_pending {
            return;
        }
        self.learned_save_pending = true;
        let timer = Timer::from_duration(Duration::from_secs(3));
        let _ = self.loop_handle.insert_source(timer, |_, _, app: &mut App| {
            app.learned_save_pending = false;
            app.predictor.save();
            TimeoutAction::Drop
        });
    }

    fn update_suggestions(&mut self) {
        let word = self.typing.word();
        self.suggestions = if !self.config.suggestions || self.typing.sensitive || self.locked() {
            vec![None; SUGGESTION_SLOTS]
        } else if !word.is_empty() {
            self.predictor.arrange(word, self.typing.previous(), &self.suggestions)
        } else if let Some(previous) = self.typing.previous() {
            let mut next: Vec<Option<String>> = self.predictor.next_words(previous, SUGGESTION_SLOTS).into_iter().map(Some).collect();
            next.resize(SUGGESTION_SLOTS, None);
            next
        } else {
            vec![None; SUGGESTION_SLOTS]
        };
        self.dirty = true;
    }

    /// The strip's suggestion slots for the current pane — the number
    /// pad family's strip gets one, the rest get SUGGESTION_SLOTS.
    fn suggestion_slots(&self) -> usize {
        if self.pane_active.as_deref().is_some_and(|p| p.starts_with("numpad")) { 1 } else { layout::SUGGESTION_SLOTS }
    }

    /// The strip's centre slot: the paste chip's (and the altcode
    /// preview's) spot while they're up.
    fn chip_slot(&self) -> usize {
        self.suggestion_slots() / 2
    }

    /// Paint and accept the same slots. Keep the ordering while waiting
    /// for the next report to confirm which line has the cursor. The
    /// strip fills from the middle out; a live chip or altcode preview
    /// takes the centre slot and the words slide past it.
    fn visible_suggestion(&self, slot: usize) -> Option<&String> {
        if self.sink.text_uncertain() {
            return None;
        }
        let centre_taken = self.typing.alt_code().is_some() || self.clipboard_chip().is_some();
        let index = layout::suggestion_index(slot, self.suggestion_slots(), centre_taken)?;
        self.suggestions.get(index)?.as_ref()
    }

    fn accept_suggestion(&mut self, index: usize) {
        let Some(suggestion) = self.visible_suggestion(index).cloned() else { return };
        let out = self.typing.accept(&suggestion);
        self.send(out);
    }

    /// What a key press computes: its outputs, and the text it types, for
    /// an alternates popup to hold back. The undo-slot bookkeeping runs
    /// here, with the compute.
    fn compute_key(&mut self, row: usize, index: usize, right_click: bool) -> (Vec<Output>, Option<String>) {
        let key = &self.rows[row][index];
        let shown = self.suggestions.clone();
        // The field's text where it can be read, for double-space and
        // sentence checks that outlast our own bookkeeping.
        self.typing.set_field_before(self.sink.before_cursor());
        let out = self.typing.key(key, right_click, self.keymap.as_mut());
        // A Symbols press or a Space/Enter off the pane flips the layer.
        self.sync_layout();
        let typed = out.iter().find_map(|o| match o {
            Output::Text(text) => Some(text.clone()),
            _ => None,
        });
        if self.typing.undid() {
            // Arranging from the old slots keeps every word where it was.
            if let Some(slots) = self.undo_slots.take() {
                self.suggestions = slots;
            }
        } else {
            self.undo_slots = self.typing.can_undo().then_some(shown);
        }
        (out, typed)
    }

    /// The text the key typed, for an alternates popup to take back.
    fn perform_key(&mut self, row: usize, index: usize, right_click: bool) -> Option<String> {
        let (out, typed) = self.compute_key(row, index, right_click);
        self.send(out);
        typed
    }

    /// The literal text a `Text` key types, so callers can hand it to
    /// `alternates` without holding a borrow on the rows.
    fn text_of(key: &Key) -> Option<String> {
        if let Kind::Text(text) = &key.kind { Some(text.clone()) } else { None }
    }

    /// The symbols preset's pane name: `default` ships as `symbols.txt`.
    fn preset_pane(&self) -> String {
        match self.config.symbols_preset.as_str() {
            "default" => "symbols".to_string(),
            preset => format!("symbols-{preset}"),
        }
    }

    /// The pane a field's content purpose calls for. The input-method
    /// context carries zwp_text_input_v1 numbering — no PIN, so date is
    /// 9 and terminal 12 (v3 numbering is one higher from `pin` on).
    /// Digits/number/phone get a numpad, terminals the cmd symbols pane,
    /// email and URL fields their shortcut keys.
    fn adaptive_pane(&self) -> Option<String> {
        if self.adaptive_off {
            return None;
        }
        Some(
            match self.field_purpose {
                // Digits/number/phone — and date, time and datetime: those
                // fields take digits and separators, which is the pad.
                2 | 3 | 4 | 9..=11 => "numpad",
                5 => "url",
                6 => "email",
                12 => "symbols-cmd",
                _ => return None,
            }
            .to_string(),
        )
    }

    /// The emoji pane's scrollable grid: recents newest-first, then each
    /// category's file rows — a header row divides each section, and the
    /// last cell row is blank-padded so sections start on a boundary.
    /// Rebuilt on each visit so the latest recents show at the top.
    fn build_emoji_grid(&mut self) {
        let blank = || Key { code: 0, width: 1.0, kind: Kind::Blank };
        let mut grid = Vec::new();
        let mut cats = Vec::new();
        let mut offsets = Vec::new();
        let mut top = 0.0f32;
        let push = |grid: &mut Vec<Vec<Key>>, offsets: &mut Vec<f32>, top: &mut f32, row: Vec<Key>| {
            offsets.push(*top);
            *top += if matches!(row.first().map(|k| &k.kind), Some(Kind::Header(_))) { EMOJI_HDR_H } else { EMOJI_ROW_H };
            grid.push(row);
        };
        let header = |title: &str| vec![Key { code: 0, width: layout::UNITS, kind: Kind::Header(title.to_string()) }];
        if !self.emoji_recent.is_empty() {
            cats.push(("emoji-recent".to_string(), 0.0));
            push(&mut grid, &mut offsets, &mut top, header("Recently used"));
            for chunk in self.emoji_recent.chunks(layout::EMOJI_COLS) {
                let mut row: Vec<Key> = chunk.iter().map(|e| Key { code: 0, width: 1.0, kind: Kind::Text(e.clone()) }).collect();
                row.resize_with(layout::EMOJI_COLS, blank);
                push(&mut grid, &mut offsets, &mut top, row);
            }
        }
        for &cat in layout::EMOJI_CATS {
            let name = format!("emoji-{cat}");
            let title = layout::EMOJI_NAV.iter().find(|(n, _, _)| *n == name).map(|(_, _, t)| *t).unwrap_or(cat);
            // The section's divider sits at its start row — a category
            // tap anchors its header at the window's top.
            cats.push((name.clone(), top));
            push(&mut grid, &mut offsets, &mut top, header(title));
            if let Some(pane) = layout::load(&name) {
                for mut row in pane.rows {
                    row.resize_with(layout::EMOJI_COLS, blank);
                    push(&mut grid, &mut offsets, &mut top, row);
                }
            }
        }
        self.emoji_grid = grid;
        self.emoji_offsets = offsets;
        self.emoji_total = top;
        self.emoji_cats = cats;
    }

    /// The grid offset a category section starts at (`0` if it isn't one).
    fn cat_start(&self, name: &str) -> f64 {
        self.emoji_cats.iter().find(|(n, _)| n == name).map(|(_, r)| *r as f64).unwrap_or(0.0)
    }

    /// The section the scrolled-to offset belongs to — the lit nav
    /// icon's name.
    fn emoji_cat_at(&self, offset: f64) -> &str {
        self.emoji_cats.iter().rev().find(|(_, start)| offset + 1e-3 >= *start as f64).map(|(n, _)| n.as_str()).unwrap_or("emoji-recent")
    }

    /// The window's rect — the pad row's second cell (`0` is the rail's
    /// gap).
    fn emoji_window(&self) -> Option<Rect> {
        self.hits.iter().find(|h| h.1 == Target::Key(usize::from(self.config.function_row), 1)).map(|h| h.0)
    }

    /// Pixels per grid unit at the window's current height.
    fn emoji_unit_h(&self) -> f64 {
        self.emoji_window().map(|r| r.h as f64 / EMOJI_VIS as f64).unwrap_or(40.0)
    }

    /// The category rail's rect — its own scrolling surface beside the
    /// window.
    fn emoji_rail(&self) -> Option<Rect> {
        self.hits.iter().find(|h| h.1 == Target::EmojiRail).map(|h| h.0)
    }

    /// Pixels per rail icon cell — `EMOJI_RAIL_CELL` row units of the
    /// rail's `EMOJI_PAD`-unit height.
    fn rail_cell_px(&self) -> f64 {
        self.emoji_rail().map(|r| r.h as f64 * layout::EMOJI_RAIL_CELL as f64 / EMOJI_PAD as f64).unwrap_or(40.0)
    }

    /// How far the rail scrolls — the icons hidden past its end, in
    /// cells.
    fn rail_max_scroll(&self) -> f64 {
        (layout::EMOJI_NAV.len() as f64 - EMOJI_PAD as f64 / layout::EMOJI_RAIL_CELL as f64).max(0.0)
    }

    /// The category under a rail position: `rail_scroll` cells up plus
    /// however deep into the rail the point falls.
    fn rail_cat_at(&self, py: f32) -> Option<Target> {
        let rail = self.emoji_rail()?;
        let idx = (self.rail_scroll + (py as f64 - rail.y as f64) / self.rail_cell_px()) as usize;
        layout::EMOJI_NAV.get(idx).map(|&(name, _, _)| Target::EmojiCat(name))
    }

    /// The furthest the window can scroll — its last edge on the grid's.
    fn emoji_max_scroll(&self) -> f64 {
        (self.emoji_total as f64 - EMOJI_VIS as f64).max(0.0)
    }

    /// The emoji pane's mounted rows: a gap for the category rail at
    /// the left edge, a pad claiming the window region (hit-tested
    /// against the grid by position), then the pinned nav row.
    fn apply_emoji_window(&mut self) {
        let blank = |width| Key { code: 0, width, kind: Kind::Blank };
        let pad = vec![blank(layout::EMOJI_RAIL_W), blank(layout::UNITS - layout::EMOJI_RAIL_W)];
        let tail = layout::parse(layout::EMOJI_TAIL).expect("the emoji tail parses");
        let mut rows = vec![pad];
        rows.extend(tail.rows);
        let mut weights = vec![EMOJI_PAD, 1.0];
        if self.config.function_row {
            rows.insert(0, self.alpha.rows[0].clone());
            weights.insert(0, layout::ROW_WEIGHTS[0]);
        }
        self.rows = layout::Layout { rows, weights };
    }

    /// The emoji grid as a flat sheet: painted into a sub-pixmap so the
    /// scrolling content clips at the window's edges, then composited at
    /// its position — headers draw as dim labels, cells as bare glyphs.
    fn paint_emoji(&mut self, pixmap: &mut PixmapMut, win: Rect, f: f32, p: &Palette) {
        let (pw, ph) = ((win.w * f).round().max(1.0) as u32, (win.h * f).round().max(1.0) as u32);
        let Some(mut sub) = Pixmap::new(pw, ph) else { return };
        let mut sub = sub.as_mut();
        let unit_h = win.h * f / EMOJI_VIS;
        let cell_w = win.w * f / layout::EMOJI_COLS as f32;
        let scroll = self.emoji_scroll as f32;
        // The first grid row reaching below the scroll line.
        let mut gr = self.emoji_offsets.partition_point(|&o| o <= scroll).saturating_sub(1);
        let mut y = (self.emoji_offsets[gr] - scroll) * unit_h;
        while gr < self.emoji_grid.len() && y < ph as f32 {
            let row = &self.emoji_grid[gr];
            let header = matches!(row.first().map(|k| &k.kind), Some(Kind::Header(_)));
            let rh = if header { EMOJI_HDR_H } else { EMOJI_ROW_H } * unit_h;
            match row.first().map(|k| &k.kind) {
                Some(Kind::Header(title)) => {
                    // The section's label, then a rule running it out to
                    // the rail — a divider, not just dim text.
                    let px = (rh * 0.7).max(9.0 * f);
                    let tw = self.renderer.text_width(title, px);
                    let tx = 10.0 * f;
                    self.renderer.text_centered(&mut sub, title, tx + tw / 2.0, y + rh / 2.0, tw + 2.0 * f, px, p.text_dim);
                    let lx = tx + tw + 10.0 * f;
                    if lx < pw as f32 - 10.0 * f {
                        self.renderer.line(&mut sub, (lx, y + rh / 2.0), (pw as f32 - 8.0 * f, y + rh / 2.0), f, p.text_dim);
                    }
                }
                _ => {
                    for (i, key) in row.iter().enumerate() {
                        let x = i as f32 * cell_w;
                        let cell = Target::EmojiCell(gr, i);
                        if matches!(key.kind, Kind::Text(_)) && (self.pressed == Some(cell) || self.hover == Some(cell)) {
                            self.renderer.fill_round_rect(&mut sub, x + f, y + f, cell_w - 2.0 * f, rh - 2.0 * f, rh / 2.0, p.key_special);
                        }
                        if let Kind::Text(t) = &key.kind {
                            let ep = (cell_w.min(rh) * 0.78).max(1.0) as u32;
                            if let Some(img) = self.icons.emoji(t, ep) {
                                let (iw, ih) = (img.width() as f32, img.height() as f32);
                                self.renderer.blit(&mut sub, img, x + (cell_w - iw) / 2.0, y + (rh - ih) / 2.0);
                            }
                        }
                    }
                }
            }
            y += rh;
            gr += 1;
        }
        pixmap.draw_pixmap(
            (win.x * f).round() as i32,
            (win.y * f).round() as i32,
            sub.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }

    /// The category rail: the section icons in a clipped column at their
    /// own scroll offset — a pill only under the lit (or held) icon; the
    /// lit one owns the section under the window's top edge.
    fn paint_rail(&mut self, pixmap: &mut PixmapMut, rail: Rect, f: f32, p: &Palette) {
        let (pw, ph) = ((rail.w * f).round().max(1.0) as u32, (rail.h * f).round().max(1.0) as u32);
        let Some(mut sub) = Pixmap::new(pw, ph) else { return };
        let mut sub = sub.as_mut();
        let cell = rail.h * f * layout::EMOJI_RAIL_CELL / EMOJI_PAD;
        let current = self.emoji_cat_at(self.emoji_scroll).to_string();
        for (k, &(name, _, _)) in layout::EMOJI_NAV.iter().enumerate() {
            let y = (k as f32 - self.rail_scroll as f32) * cell;
            if y + cell < 0.0 || y > ph as f32 {
                continue;
            }
            let target = Target::EmojiCat(name);
            let fill = if name == current {
                Some(p.accent)
            } else if self.pressed == Some(target) {
                Some(p.key_pressed)
            } else if self.hover == Some(target) {
                Some(p.key_hover)
            } else {
                None
            };
            if let Some(fill) = fill {
                self.renderer.fill_round_rect(&mut sub, 2.0 * f, y + 2.0 * f, pw as f32 - 4.0 * f, cell - 4.0 * f, cell / 3.0, fill);
            }
            let label = layout::pane_label(name);
            let ep = ((pw as f32).min(cell) * 0.72).max(1.0) as u32;
            if let Some(img) = self.icons.emoji(label, ep) {
                let (iw, ih) = (img.width() as f32, img.height() as f32);
                self.renderer.blit(&mut sub, img, (pw as f32 - iw) / 2.0, y + (cell - ih) / 2.0);
            }
        }
        pixmap.draw_pixmap(
            (rail.x * f).round() as i32,
            (rail.y * f).round() as i32,
            sub.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }
    /// shows, deduped and capped.
    fn record_emoji(&mut self, emoji: &str) {
        self.emoji_recent.retain(|e| e != emoji);
        self.emoji_recent.insert(0, emoji.to_string());
        self.emoji_recent.truncate(EMOJI_RECENT_MAX);
        if !crate::config::greeter() {
            let _ = crate::config::write_atomic(&crate::config::data_dir().join("emoji-recent.txt"), &self.emoji_recent.join(" "));
        }
    }

    /// The symbols pane while the ?123 layer is up: its rows plus the
    /// function row when that's on. The alpha layout returns otherwise —
    /// or the pane the focused field's kind asks for, when adaptive
    /// layouts are on.
    fn sync_layout(&mut self) {
        let want = if self.pane_lock {
            // The manual lock outranks both the symbols layer and the
            // field's kind — it ends only on the key's own tap.
            Some(self.lock_pane.clone())
        } else if self.typing.symbols() {
            Some(self.pane_name.clone())
        } else if self.config.adaptive_layouts {
            self.adaptive_pane()
        } else {
            None
        };
        if want == self.pane_active {
            return;
        }
        self.pane_active = want;
        if self.pane_active.as_deref() == Some("emoji") {
            // The scrollable pane: recents + categories into one grid —
            // rebuilt each visit, the window mounted over the tail.
            self.build_emoji_grid();
            self.apply_emoji_window();
        } else {
            self.rows = match &self.pane_active {
                Some(name) => {
                    let mut rows = self
                        .panes
                        .entry(name.clone())
                        .or_insert_with(|| layout::load(name).unwrap_or_else(|| layout::load("symbols").expect("embedded symbols pane")))
                        .clone();
                    // Row 0 is always the function-row slot — empty when
                    // it's off, since `targets` skips index 0 either way.
                    // The numpad family ignores the media/F row
                    // ("number intent").
                    if self.config.function_row && !name.starts_with("numpad") {
                        rows.rows.insert(0, self.alpha.rows[0].clone());
                        rows.weights.insert(0, layout::ROW_WEIGHTS[0]);
                    } else {
                        rows.rows.insert(0, Vec::new());
                        rows.weights.insert(0, 0.0);
                    }
                    rows
                }
                None => self.alpha.clone(),
            };
        }
        self.hover = None;
        self.pressed = None;
        // The rebuild put the mode row at index 0; `layout_hits` re-arms
        // the F-row swap if Fn is still on.
        self.fn_armed = false;
        self.split_tail = false;
        self.apply_adaptive_size();
        self.layout_hits();
        self.dirty = true;
    }

    /// A pane narrower than the alpha layout (the number field's numpad)
    /// resizes the floating keyboard down to fit: the pane spans the
    /// keyboard's height and its unit is its own row height — square
    /// keys, so the pad comes out narrow (about half the board) rather
    /// than wide. Leaving it restores the configured size. Docked and
    /// locked stay put — their size is a shell-arranged band, not a
    /// floating box.
    fn apply_adaptive_size(&mut self) {
        let want = if self.pane_active.is_none() || self.docked() || self.locked() {
            None
        } else {
            let first_row = usize::from(self.config.function_row);
            // The pane's own width — the function row rides on top but
            // doesn't count.
            let units = self.rows.iter().skip(first_row).map(|row| row.iter().map(|k| k.width).sum::<f32>()).fold(0.0f32, f32::max);
            if units <= 0.0 || units >= layout::UNITS * 0.85 {
                None
            } else {
                let pane_weights: f32 = self.rows.weights.iter().skip(first_row).sum::<f32>() + layout::STRIP_WEIGHT;
                let alpha_weights = layout::ROW_WEIGHTS[first_row..].iter().sum::<f32>() + layout::STRIP_WEIGHT;
                // The pane spans the keyboard's height; its unit keeps the
                // letter keys' aspect (unit·pane_rows = unit·alpha_rows ·
                // letter aspect), so pad keys look like letter keys — and
                // its width falls out at about half the board.
                let row_unit = (self.config.height as f32 - 2.0 * layout::PAD) / pane_weights;
                let unit = row_unit * (self.config.width as f32 - 2.0 * layout::PAD) / layout::UNITS * alpha_weights
                    / (self.config.height as f32 - 2.0 * layout::PAD).max(1.0);
                let min_unit = (MIN_W as f32 - 2.0 * layout::PAD) / layout::UNITS * alpha_weights / pane_weights;
                Some((
                    (units * unit + 2.0 * layout::PAD).round().max(units * min_unit + 2.0 * layout::PAD) as u32,
                    self.config.height.max(MIN_H),
                ))
            }
        };
        if want == self.adaptive_size {
            return;
        }
        let prev = self.adaptive_size;
        self.adaptive_size = want;
        let (w, h) = self.size();
        if !self.docked() && !self.locked() {
            // Pop/drop only — mid-pane size changes stay put, else the
            // shift feeds the surface-local drag math back on itself.
            if prev.is_none() != self.adaptive_size.is_none() {
                // The pad pops centered on the board's spot and the
                // board re-centers on the pad on the way back.
                let (pw, ph) = prev.unwrap_or((self.config.width, self.config.height));
                self.config.x += (pw as i32 - w as i32) / 2;
                self.config.y += (ph as i32 - h as i32) / 2;
            }
            if let Some((ow, oh)) = self.output_size() {
                // Whichever edge the new surface can't fit stays flush.
                self.config.x = self.config.x.clamp(0, (ow - w as i32).max(0));
                self.config.y = self.config.y.clamp(0, (oh - h as i32).max(0));
            }
        }
        if let Some(layer) = &self.layer {
            layer.set_size(w, h);
            if self.config.split && !self.docked() && !self.locked() {
                // The band's spot is the output's bottom edge; a pane
                // pops out to the bottom-right — where the pad sits on
                // a numeric keyboard — the margin's meaning flips with
                // the anchor.
                if self.adaptive_size.is_some() {
                    layer.set_anchor(Anchor::TOP | Anchor::LEFT);
                    if prev.is_none()
                        && let Some((ow, oh)) = self.output_size()
                    {
                        self.config.x = (ow - w as i32).max(0);
                        self.config.y = (oh - h as i32).max(0);
                    }
                    layer.set_margin(self.config.y, 0, 0, self.config.x);
                } else {
                    layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT);
                    layer.set_margin(0, 0, 0, 0);
                }
            } else if !self.docked() && !self.locked() {
                // Regular floating keeps the top anchor — the pane pops
                // at the shared spot, the board slides back on-screen.
                layer.set_margin(self.config.y, 0, 0, self.config.x);
            }
            layer.commit();
        }
        self.dirty = true;
    }

    /// A character key's long-press alternates: its shifted glyph unless
    /// it's just a case change, then each glyph's accent variants. Every
    /// symbol is already a tap or Shift-tap on the board, so the popup has
    /// none. Returns the items and which one the corner hints at — the
    /// first not already a visible key label. `text` is a `Text` key's
    /// literal glyph — its base, and it has no shifted form.
    fn alternates(&mut self, code: u16, text: Option<String>) -> (Vec<AltItem>, Option<usize>) {
        // An arrow's hold alternate is its nav key: a pick emits the code.
        if self.config.arrow_nav
            && let Some(nav) = layout::nav_key(code)
        {
            return (vec![AltItem { label: layout::nav_label(code).to_string(), code: Some(nav) }], Some(0));
        }
        let Some(km) = self.keymap.as_mut() else { return (Vec::new(), None) };
        let Some(base) = text.or_else(|| km.label(code, false, false)) else {
            return (Vec::new(), None);
        };
        let shifted = km.label(code, true, false);
        let mut items: Vec<String> = Vec::new();
        // `symbol_hints` opts back into leading with a glyph already on
        // the board (GBoard's touch-&-hold-for-symbols map).
        if self.config.symbol_hints
            && let Some(hint) = layout::symbol_hint(&base)
        {
            items.push(hint.to_string());
        }
        if let Some(shifted) = &shifted
            && *shifted != base
            && shifted.to_lowercase() != base.to_lowercase()
            && !items.contains(shifted)
        {
            items.push(shifted.clone());
        }
        for glyph in [Some(&base), shifted.as_ref()].into_iter().flatten() {
            // `punct_hold`: "."'s long press is the punctuation cluster.
            let table = if self.config.punct_hold && glyph == "." { ",;:!?'…" } else { layout::alternates(glyph) };
            for ch in table.chars() {
                let item = ch.to_string();
                if !items.contains(&item) {
                    items.push(item);
                }
            }
        }
        let hint_at = if self.config.symbol_hints {
            // The user asked for hints at what's already a tap away, so
            // the first item leads as the hint.
            (!items.is_empty()).then_some(0)
        } else {
            let visible = self.visible_glyphs();
            items.iter().position(|item| !visible.contains(item))
        };
        let items = items.into_iter().map(|label| AltItem { label, code: None }).collect();
        (items, hint_at)
    }

    /// Every glyph a key on the board already labels, plain or shifted: a
    /// popup hint that names one of them only says what's a tap away.
    fn visible_glyphs(&mut self) -> std::collections::HashSet<String> {
        let mut glyphs = std::collections::HashSet::new();
        let Some(km) = self.keymap.as_mut() else { return glyphs };
        for key in self.rows.iter().flatten() {
            match &key.kind {
                Kind::Char => {
                    for shift in [false, true] {
                        if let Some(label) = km.label(key.code, shift, false) {
                            glyphs.insert(label);
                        }
                    }
                }
                Kind::Text(text) => {
                    glyphs.insert(text.clone());
                }
                _ => {}
            }
        }
        glyphs
    }

    /// A character's long press fired: open the alternates strip above it,
    /// holding the press's output back for a pick or a late tap.
    fn open_alternates(&mut self, row: usize, index: usize, pending: PendingPress) {
        let key = &self.rows[row][index];
        let (code, text) = (key.code, Self::text_of(key));
        let (mut items, _) = self.alternates(code, text);
        if items.is_empty() {
            dlog(format!("popup skipped for {code}: no alternates"));
            self.send_quiet(pending.outputs);
            return;
        }
        // Match the case the press typed: caps, or a one-shot Shift.
        // Code items (nav picks) keep their name — HOME reads wrong.
        if self.typing.caps() || (pending.typed.chars().all(|c| c.is_alphabetic()) && pending.typed == pending.typed.to_uppercase()) {
            for item in &mut items {
                if item.code.is_none() {
                    item.label = item.label.to_uppercase();
                }
            }
        }
        // Nothing is pre-selected: releasing where the hold started
        // commits the letter; only a deliberate slide onto a cell picks.
        let selected = None;
        dlog(format!("popup opened for {code}: typed={:?} selected={selected:?}", pending.typed));
        self.popup = Some(Popup { row, index, pending, items, selected });
    }

    /// The popup strip over its key: one cell per item, kept on the panel.
    /// Returns it and the cell width, in logical pixels.
    fn popup_strip(&self) -> Option<(Rect, f32)> {
        let popup = self.popup.as_ref()?;
        let key = self.hits.iter().find(|(_, t)| *t == Target::Key(popup.row, popup.index))?.0;
        let (w, _) = self.size();
        let cell = (key.w * 0.85).max(30.0);
        let h = key.h * 0.9;
        let strip_w = cell * popup.items.len() as f32;
        let x = (key.x + key.w / 2.0 - strip_w / 2.0).clamp(layout::PAD, w as f32 - strip_w - layout::PAD);
        let y = (key.y - h - layout::PAD * 0.5).max(layout::PAD);
        Some((Rect { x, y, w: strip_w, h }, cell))
    }

    /// The popup cell under `pos`: forgiving vertically so a slide keeps a
    /// cell picked, and clamped at the ends so sliding past them picks the
    /// edge cells.
    /// The pointer is over the key a hold started on — where releasing
    /// commits the press, not an escape.
    fn on_held_key(&self, row: usize, index: usize) -> bool {
        match self.hit(self.pointer_pos) {
            Some(Target::Key(r, i)) | Some(Target::EmojiCell(r, i)) => r == row && i == index,
            _ => false,
        }
    }

    fn popup_cell(&self, pos: (f64, f64)) -> Option<usize> {
        let popup = self.popup.as_ref()?;
        let (rect, cell) = self.popup_strip()?;
        let (px, py) = (pos.0 as f32, pos.1 as f32);
        // Slop above and to the sides for overshooting fingers; none
        // below — dropping back onto the key is an escape, not a pick.
        if py < rect.y - rect.h * 0.6 || py > rect.y + rect.h || px < rect.x - cell * 0.5 || px > rect.x + rect.w + cell * 0.5 {
            return None;
        }
        Some(((px - rect.x) / cell).clamp(0.0, popup.items.len() as f32 - 1.0) as usize)
    }

    /// A key was pressed: its long press fires after `LONG_PRESS`, otherwise
    /// releasing is a click (see `on_release`). What firing does depends on
    /// `kind` — a modifier's long press, a character's alternates popup,
    /// the spacebar's cursor slide.
    fn start_hold(&mut self, row: usize, index: usize, kind: HoldKind) {
        self.stop_repeat();
        // A hold overwritten without a release leaves its timer armed: it
        // would fire into (and consume) this one. Drop it.
        if let Some(stale) = self.hold.take() {
            self.loop_handle.remove(stale.token);
            dlog("press: a pending hold was replaced");
        }
        let timer = Timer::from_duration(LONG_PRESS);
        let token = self.loop_handle.insert_source(timer, move |_, _, app: &mut App| {
            // Emoji-cell and rail holds never fire — and their "row"
            // isn't in `rows` for the lookups below anyway.
            if matches!(app.hold.as_ref().map(|h| &h.kind), Some(HoldKind::Emoji(_) | HoldKind::Cat(_))) {
                return TimeoutAction::Drop;
            }
            // The move grip held without a slide: the layout switcher.
            if matches!(app.hold.as_ref().map(|h| &h.kind), Some(HoldKind::Layout)) {
                app.hold.take();
                app.open_mode_menu();
                return TimeoutAction::Drop;
            }
            let code = app.rows[row][index].code;
            // A tap-cycling modifier's hold is for two-thumb chords — no
            // long-press action (double-tap is caps now); the release still
            // taps. Leave the hold for it.
            if app.hold.as_ref().is_some_and(|h| matches!(h.kind, HoldKind::Modifier)) && app.typing.tap_cycles(code) {
                return TimeoutAction::Drop;
            }
            // A deferred tap with no alternates opens no popup — the hold
            // stays so the release still decides where the finger ended.
            if matches!(app.hold.as_ref().map(|hold| &hold.kind), Some(HoldKind::Popup(_)))
                && app.alternates(code, Self::text_of(&app.rows[row][index])).0.is_empty()
            {
                return TimeoutAction::Drop;
            }
            let hold = app.hold.take();
            match hold.map(|hold| hold.kind) {
                Some(HoldKind::Popup(pending)) => app.open_alternates(row, index, pending),
                Some(HoldKind::Cursor) => {
                    let step = app.hits.iter().find(|(_, t)| *t == Target::Key(row, index)).map(|hit| hit.0.h * 0.6).unwrap_or(24.0) as f64;
                    app.cursor_slide = Some(CursorSlide {
                        anchor: app.pointer_pos.0,
                        armed: app.config.swipe_deadzone == 0,
                        emitted: 0,
                        step,
                        accel: if app.config.spacebar_accel { app.config.spacebar_accel_level as f64 * 0.10 } else { 0.0 },
                    });
                }
                _ => {
                    dlog(format!("hold timer: non-popup hold fired on code {code}"));
                    if app.finger.is_some() {
                        app.touch_cycle = Some((code, app.typing.mods().latch(code)));
                    }
                    let out = app.typing.long_press(code);
                    app.send(out);
                }
            }
            app.dirty = true;
            TimeoutAction::Drop
        });
        if let Ok(token) = token {
            self.hold = Some(Hold { token, row, index, kind });
        }
    }

    /// Repeats a raw key code — the nav key an Alt-held arrow became —
    /// rather than re-pressing the key under the finger.
    fn start_repeat_code(&mut self, code: u16) {
        self.stop_repeat();
        let delay = Duration::from_millis(self.config.key_repeat_delay.max(50));
        let interval = Duration::from_millis(self.config.key_repeat_interval.max(10));
        let timer = Timer::from_duration(delay);
        self.repeat = self
            .loop_handle
            .insert_source(timer, move |_, _, app: &mut App| {
                app.send(vec![Output::Key { code, held: vec![] }]);
                TimeoutAction::ToDuration(interval)
            })
            .ok()
            .map(|token| (token, code));
    }

    fn start_repeat(&mut self, row: usize, index: usize) {
        self.stop_repeat();
        let code = self.rows[row][index].code;
        let delay = Duration::from_millis(self.config.key_repeat_delay.max(50));
        let interval = Duration::from_millis(self.config.key_repeat_interval.max(10));
        let timer = Timer::from_duration(delay);
        self.repeat = self
            .loop_handle
            .insert_source(timer, move |_, _, app: &mut App| {
                app.perform_key(row, index, false);
                TimeoutAction::ToDuration(interval)
            })
            .ok()
            .map(|token| (token, code));
    }

    /// Stop key repeat, and drop a modifier hold without acting on it.
    /// Another field got focus, or this one lost it: a key held in the old
    /// field must not go on in the new one, and neither must a modifier's
    /// long press. Except Tab: going from field to field is what it does.
    fn stop_repeat_of_old_field(&mut self) {
        if self.popup.is_some() || self.hold.is_some() {
            dlog("field event ended a pending press/popup");
        }
        if !matches!(self.repeat, Some((_, layout::KEY_TAB))) {
            self.stop_repeat();
        }
        // A popup's pick would replace the old field's last character, and
        // a slide's arrows would go to the new one.
        self.popup = None;
        self.cursor_slide = None;
        self.backspace_slide = None;
    }

    fn stop_repeat(&mut self) {
        if let Some((token, _)) = self.repeat.take() {
            self.loop_handle.remove(token);
        }
        if let Some(hold) = self.hold.take() {
            self.loop_handle.remove(hold.token);
        }
    }

    // ------------------------------------------------------------ geometry

    /// Split mode restricts the surface's input region to the keys, so
    /// the thumb gap doesn't eat touches meant for what's behind it.
    /// The surface's input region: the whole surface normally; on a split
    /// layout the union of key rects (the middle gap passes clicks). The
    /// dock is a solid band — its margins are painted, so they keep the
    /// clicks rather than passing them to what's behind.
    /// The floating split's two panels, `(left_end, right_start)` in
    /// surface units: the widest left-cluster rect's right edge and the
    /// leftmost right-cluster rect — the true spans, since per-row key
    /// edges vary. The transparent middle between them is click-through.
    fn split_panels(&self) -> Option<(f32, f32)> {
        if !self.floating_split() {
            return None;
        }
        let (w, _) = self.size();
        let mid = w as f32 / 2.0;
        let left_end = self.hits.iter().filter(|(r, _)| r.x + r.w <= mid).map(|(r, _)| r.x + r.w + layout::KEY_GAP).fold(0.0, f32::max);
        let right_start = self
            .hits
            .iter()
            .filter(|(r, _)| r.x >= mid)
            .map(|(r, _)| r.x - layout::KEY_GAP)
            .fold(f32::MAX, f32::min)
            .min(w as f32)
            .max(left_end);
        Some((left_end, right_start))
    }

    fn apply_input_region(&mut self) {
        let split = self.split_active();
        // Overlays paint between (and off) key rects — the mode menu by
        // the grip, an alternates popup above its key. On the split's
        // hole-y region their cells would fall through to the window
        // behind; fold them in while one is up.
        let overlay = self.mode_menu.is_some() || self.popup.is_some() || self.clip_menu.is_some();
        if split == self.region_split && overlay == self.region_overlay && self.region_area.is_none() {
            return;
        }
        let Some(surface) = self.surface() else { return };
        if split && !self.docked() {
            let region = self.compositor.wl_compositor().create_region(&self.qh, ProtocolData);
            {
                // The floating split: the two painted panels are the
                // region — the transparent middle stays click-through,
                // but a tap anywhere on a panel lands here.
                let (_, sh) = self.size();
                if let Some((left_end, right_start)) = self.split_panels() {
                    region.add(0, 0, left_end.ceil() as i32, sh as i32);
                    region.add(right_start.floor() as i32, 0, (self.size().0 as i32 - right_start.floor() as i32).max(0), sh as i32);
                }
                // Overlays reach past the panels — the mode menu by the
                // grip, an alternates popup above its key, the tour card.
                for rect in [
                    self.mode_menu_rect().map(|m| m.0),
                    self.popup_strip().map(|p| p.0),
                    self.clip_menu_layout().map(|m| m.0),
                    self.tutorial_layout().map(|t| t.card),
                ]
                .into_iter()
                .flatten()
                {
                    let x0 = rect.x.floor() as i32;
                    let y0 = rect.y.floor() as i32;
                    region.add(x0, y0, (rect.x + rect.w).ceil() as i32 - x0, (rect.y + rect.h).ceil() as i32 - y0);
                }
            }
            surface.set_input_region(Some(&region));
            region.destroy();
        } else {
            surface.set_input_region(None);
        }
        self.region_split = split;
        self.region_overlay = overlay;
        self.region_area = None;
    }

    fn layout_hits(&mut self) {
        // Fn armed: row 0 shows F1–F12 whatever the mode (a laptop's Fn);
        // disarm restores the configured row. `sync_layout` rebuilds the
        // row on a pane switch, so it clears `fn_armed` to re-derive.
        let armed = self.typing.mods().is_active(layout::KEY_FN);
        if armed != self.fn_armed {
            self.fn_armed = armed;
            if self.rows.weights.first().is_some_and(|w| *w > 0.0) {
                self.rows.rows[0] = if armed { layout::rows(false, false, true).rows.remove(0) } else { self.alpha.rows[0].clone() };
            }
        }
        // Split's tail row carries a spacebar per thumb cluster; the
        // single bar comes back when the clusters merge — rebuilds
        // re-derive it like the F-row swap.
        let split = self.split_active();
        if split != self.split_tail {
            self.split_tail = split;
            if self.pane_active.is_none()
                && let Some(tail) = self.rows.rows.last_mut()
            {
                *tail = if split {
                    layout::split_tail(self.alpha.rows.last().cloned().unwrap_or_default())
                } else {
                    self.alpha.rows.last().cloned().unwrap_or_default()
                };
            }
        }
        let (_, h) = self.size();
        let (kx, kw) = self.key_area();
        let h = h as f32;
        let emoji_pane = self.pane_active.as_deref() == Some("emoji");
        let split_gap = if self.split_active() { self.config.split_gap } else { 0.0 };
        let docked = self.docked() && !self.locked();
        // Split pins its clusters to the surface's edges at the unsplit
        // board's key scale — floating's `config.width`, the dock's
        // `dock_width` — and the middle gap is whatever width is left.
        let pinned = if self.floating_split() {
            Some(self.config.width as f32)
        } else if self.docked() && self.split_active() && !self.locked() {
            Some(self.config.dock_width as f32)
        } else {
            None
        };
        // Suggestion tiles size to their content: each slot's wanted
        // width in logical px, 0 for empty (which the layout squashes).
        let px = self.font_px(1.0) * 0.72;
        let chip = self.chip_slot();
        let mut sugg_px = Vec::with_capacity(self.suggestion_slots());
        for i in 0..self.suggestion_slots() {
            let text = if i == chip
                && let Some((code, kind, c)) = self.typing.alt_code()
            {
                match kind {
                    crate::typing::AltKind::Hex => format!("U+{code:04X} → {c}"),
                    _ => format!("{code} → {c}"),
                }
            } else if i == chip
                && let Some(text) = self.clipboard_chip()
            {
                // Icon + the copy's first line; the icon runs ~1.75× the
                // strip text size.
                let preview: String = text.lines().next().unwrap_or_default().trim().chars().take(48).collect();
                sugg_px.push(px * 1.75 + self.renderer.text_width(&preview, px) + 8.0);
                continue;
            } else {
                self.visible_suggestion(i).cloned().unwrap_or_default()
            };
            sugg_px.push(self.renderer.text_width(&text, px) + 8.0);
        }
        self.hits = layout::targets(
            kw,
            h,
            self.config.function_row,
            emoji_pane,
            split_gap,
            docked || pinned.is_some(),
            &sugg_px,
            &self.rows,
            pinned,
        );
        if kx != 0.0 {
            for (rect, _) in &mut self.hits {
                rect.x += kx;
            }
        }
        self.apply_input_region();
        // On the lock screen KWin places the keyboard and shows or hides it,
        // so the grip, × and the resize corner aren't drawn.
        if self.locked() {
            self.hits.retain(|&(_, target)| {
                !matches!(target, Target::Move | Target::Hide | Target::Resize | Target::Settings | Target::Numpad | Target::Clipboard)
            });
        }
        // A queued tour starts once live hit rects exist — never on the
        // lock screen, whose hits are stripped anyway.
        if self.tutorial_want && self.shown() && !self.locked() {
            self.tutorial_want = false;
            self.start_tutorial();
        }
        // The smoke harness clicks real hit geometry: `NK_HIT_DUMP` names
        // a file that gets one `name cx cy` line per live hit rect.
        if let Some(dump) = std::env::var_os("NK_HIT_DUMP") {
            self.dump_hits(std::path::Path::new(&dump));
        }
    }

    /// One `name cx cy` line per live hit rect — the name is the harness's
    /// vocabulary: the keymap's label for characters, `sugg:N` for the
    /// slot showing suggestion N, and the strip targets by name.
    fn dump_hits(&mut self, path: &std::path::Path) {
        let centre_taken = self.typing.alt_code().is_some() || self.clipboard_chip().is_some();
        let slots = self.suggestion_slots();
        let mut out = String::new();
        for (rect, target) in self.hits.clone() {
            let name = match target {
                Target::Suggestion(slot) => layout::suggestion_index(slot, slots, centre_taken).map(|i| format!("sugg:{i}")),
                Target::Key(r, i) => self.rows.get(r).and_then(|row| row.get(i)).cloned().map(|key| self.hit_key_name(&key)),
                _ => Some(self.hit_target_name(target)),
            };
            if let Some(name) = name {
                out += &format!("{} {} {}\n", name, (rect.x + rect.w / 2.0) as i32, (rect.y + rect.h / 2.0) as i32);
            }
        }
        let _ = std::fs::write(path, out);
    }

    /// A strip target's harness name.
    fn hit_target_name(&self, target: Target) -> String {
        match target {
            Target::Esc => "esc".into(),
            Target::Move => "move".into(),
            Target::Resize => "resize".into(),
            Target::Settings => "gear".into(),
            Target::Emoji => "emoji".into(),
            Target::Numpad => "numpad".into(),
            Target::Clipboard => "clipboard".into(),
            Target::Hide => "hide".into(),
            Target::EmojiRail => "emoji-rail".into(),
            Target::EmojiCat(cat) => format!("cat:{cat}"),
            Target::EmojiCell(r, c) => format!("cell:{r},{c}"),
            _ => format!("{target:?}"),
        }
    }

    /// A key's harness name: the character it types, or the evdev code's
    /// well-known name for the special and modifier keys.
    fn hit_key_name(&mut self, key: &Key) -> String {
        match &key.kind {
            Kind::Char => self.keymap.as_mut().and_then(|km| km.label(key.code, false, false)).unwrap_or_else(|| key.code.to_string()),
            Kind::Space => "space".into(),
            Kind::Symbols => if self.pane_active.is_some() { "abc" } else { "?123" }.into(),
            Kind::Pane(name) => name.clone(),
            Kind::Text(text) => text.clone(),
            Kind::Resize => "resize".into(),
            _ => match key.code {
                c if layout::is_shift(c) => "shift",
                c if layout::is_ctrl(c) => "ctrl",
                layout::MOD_ALT_L => "alt",
                layout::MOD_ALT_R => "altgr",
                c if layout::is_super(c) => "super",
                layout::KEY_BACKSPACE => "bk",
                layout::KEY_ENTER => "enter",
                layout::KEY_TAB => "tab",
                layout::KEY_LEFT => "left",
                layout::KEY_RIGHT => "right",
                layout::KEY_UP => "up",
                layout::KEY_DOWN => "down",
                layout::KEY_FN => "fn",
                _ => "key",
            }
            .into(),
        }
    }
    fn hit(&self, (px, py): (f64, f64)) -> Option<Target> {
        let target = self.hits.iter().find(|(r, _)| r.grown(layout::KEY_GAP / 2.0).contains(px as f32, py as f32)).map(|hit| hit.1)?;
        // The emoji pane's window pad isn't a key — the point maps into
        // the scrolling grid at its own coordinates.
        if self.pane_active.as_deref() == Some("emoji") {
            if target == Target::EmojiRail {
                return self.rail_cat_at(py as f32);
            }
            if let Target::Key(r, i) = target
                && r == usize::from(self.config.function_row)
                && i == 1
            {
                return self.emoji_cell_at(px as f32, py as f32);
            }
        }
        Some(target)
    }

    /// The grid cell under a window position: `emoji_scroll` rows up the
    /// grid plus however deep into the window the point falls.
    fn emoji_cell_at(&self, px: f32, py: f32) -> Option<Target> {
        let win = self.emoji_window()?;
        let y = self.emoji_scroll as f32 + (py - win.y) / (win.h / EMOJI_VIS);
        if y < 0.0 {
            return None;
        }
        let gr = self.emoji_offsets.partition_point(|&o| o <= y).saturating_sub(1);
        let row = self.emoji_grid.get(gr)?;
        let gc = ((px - win.x) / (win.w / layout::EMOJI_COLS as f32)) as usize;
        Some(Target::EmojiCell(gr, gc.min(row.len() - 1)))
    }

    fn set_cursor(&self, target: Option<Target>) {
        if let Some(device) = &self.cursor_device {
            let shape = match target {
                Some(Target::Move) => Shape::Move,
                Some(Target::Resize) => Shape::NwseResize,
                _ => Shape::Default,
            };
            device.set_shape(self.pointer_serial, shape);
        }
    }

    /// Keeps the panel on the output. After a resolution or scale change, or on
    /// a smaller monitor, the saved position (or size) may no longer fit, and a
    /// panel whose move handle is off-screen can't be dragged back.
    fn fit_to_output(&mut self) {
        if self.docked() {
            self.dirty = true;
            return;
        }
        if self.locked() {
            // The screen's size can arrive after the lock-screen panel is made
            // (when KWin starts us while the screen is locked): size it again.
            if let Some(output) = self.lock_output.clone() {
                let size = self.size_for_lock_screen(&output);
                if size != self.lock_size {
                    self.lock_size = size;
                    self.pool = None;
                    self.dirty = true;
                }
            }
            return;
        }
        if let Some((ow, oh)) = self.output_size() {
            self.fit_to(ow, oh);
        }
    }

    fn fit_to(&mut self, ow: i32, oh: i32) {
        if self.drag.is_some() || self.locked() || ow <= 0 || oh <= 0 {
            return;
        }
        let (mut w, mut h) = (self.config.width, self.config.height);
        if w as i32 > ow || h as i32 > oh {
            // Shrink, keeping the panel's shape.
            let f = (ow as f32 / w as f32).min(oh as f32 / h as f32);
            w = ((w as f32 * f).floor() as u32).max(MIN_W.min(ow as u32));
            h = ((h as f32 * f).floor() as u32).max(MIN_H.min(oh as u32));
        }
        let x = self.config.x.clamp(0, (ow - w as i32).max(0));
        let y = self.config.y.clamp(0, (oh - h as i32).max(0));
        // An equal config normally means nothing to do — but the floating
        // split's surface is the *output's* size, which `size()` may only
        // have learned after the surface's creation (it starts at the
        // config width). Don't skip it: the branch below still applies
        // the output-wide size.
        if (w, h, x, y) == (self.config.width, self.config.height, self.config.x, self.config.y) && !self.floating_split() {
            return;
        }
        self.record_position(x, y);
        (self.config.width, self.config.height) = (w, h);
        if let Some(layer) = &self.layer {
            if self.floating_split() {
                // The split's surface is the output's width and anchored
                // to its bottom edge — the config size doesn't move it.
                let (sw, sh) = self.size();
                layer.set_size(sw, sh);
            } else {
                layer.set_size(w, h);
                layer.set_margin(y, 0, 0, x);
            }
            layer.commit();
        }
        self.config_dirty = true;
        self.dirty = true;
    }

    /// Logical size of the output the panel is on. Before the compositor has
    /// placed it, only a lone output is a safe guess: with several, the panel
    /// may land on any of them.
    fn output_size(&self) -> Option<(i32, i32)> {
        let output = match &self.panel_output {
            Some(o) => o.clone(),
            None => {
                let mut all = self.output_state.outputs();
                let first = all.next()?;
                if all.next().is_some() {
                    return None;
                }
                first
            }
        };
        self.output_state.info(&output)?.logical_size
    }

    /// The compositor closes the panel when its output goes away. Unless the
    /// user hid it, bring it back on whichever output is left.
    /// With several outputs the panel is fitted once the compositor says which
    /// one it is on (wl_surface.enter). A panel placed entirely off-screen
    /// never gets that, so if it hasn't arrived shortly after mapping, fit to
    /// the smallest output: a position valid there is valid on all of them.
    fn schedule_offscreen_check(&mut self) {
        let timer = Timer::from_duration(Duration::from_millis(500));
        let _ = self.loop_handle.insert_source(timer, |_, _, app: &mut App| {
            if app.layer.is_some() && app.panel_output.is_none() {
                let smallest = app
                    .output_state
                    .outputs()
                    .filter_map(|o| app.output_state.info(&o)?.logical_size)
                    .min_by_key(|&(w, h)| w as i64 * h as i64);
                if let Some((w, h)) = smallest {
                    app.fit_to(w, h);
                }
            }
            TimeoutAction::Drop
        });
    }

    fn schedule_reshow(&mut self) {
        let timer = Timer::from_duration(Duration::from_millis(300));
        let _ = self.loop_handle.insert_source(timer, |_, _, app: &mut App| {
            if app.layer.is_none() && app.config.start_visible && app.output_state.outputs().next().is_some() {
                app.show();
            }
            TimeoutAction::Drop
        });
    }

    // ------------------------------------------------------------ drawing

    fn palette(&self) -> Palette {
        let by_preference = if self.system_dark { DARK } else { LIGHT };
        match self.config.theme {
            ThemeChoice::Dark => DARK,
            ThemeChoice::Light => LIGHT,
            ThemeChoice::SystemColors => self.system_colors.unwrap_or(by_preference),
        }
    }

    /// The buffer's pixels per logical unit (fractional when offered).
    fn draw_scale(&self) -> f32 {
        if self.fractional.is_some() && self.scale120 > 0 { self.scale120 as f32 / 120.0 } else { self.scale.max(1) as f32 }
    }

    /// Text size from the panel's row unit — a normal key's height (see
    /// `paint`; the surface height is the logical one, pre-scale).
    fn font_px(&self, f: f32) -> f32 {
        let skipped = usize::from(!self.config.function_row && self.pane_active.is_none());
        let weight: f32 = self.rows.weights.iter().skip(skipped).sum::<f32>() + layout::STRIP_WEIGHT;
        let unit_h = (self.size().1 as f32 - 2.0 * layout::PAD) / weight;
        (unit_h * 0.42).clamp(9.0, 30.0) * f
    }

    fn draw(&mut self) {
        let Some(surface) = self.surface() else { return };
        if !self.configured {
            return;
        }
        let f = self.draw_scale();
        let fractional = self.fractional.is_some() && self.scale120 > 0;
        let (pw, ph) = self.buffer_size(f);
        if pw <= 0 || ph <= 0 {
            return;
        }
        // Draw straight into the shared buffer: no second full-size image,
        // which matters on a 4K screen at 200% (four times the pixels).
        let mut pool = match self.pool.take() {
            Some(pool) => pool,
            None => match SlotPool::new((pw * ph * 4) as usize, &self.shm) {
                Ok(pool) => pool,
                Err(err) => {
                    eprintln!("nebulakeys: shm pool: {err}");
                    return;
                }
            },
        };
        let Ok((buffer, canvas)) = pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888) else {
            self.pool = Some(pool);
            return;
        };
        canvas.fill(0); // a reused slot still holds an older frame
        let Some(mut pixmap) = PixmapMut::from_bytes(canvas, pw as u32, ph as u32) else {
            self.pool = Some(pool);
            return;
        };
        self.paint(&mut pixmap, f);
        rgba_to_argb(canvas);
        self.pool = Some(pool);
        match &self.fractional {
            Some((_, viewport)) if fractional => {
                surface.set_buffer_scale(1);
                let (w, h) = self.size();
                viewport.set_destination(w as i32, h as i32);
            }
            _ => surface.set_buffer_scale(self.scale.max(1)),
        }
        surface.damage_buffer(0, 0, pw, ph);
        surface.frame(&self.qh, FrameCallbackData(surface.clone()));
        if buffer.attach_to(&surface).is_err() {
            return;
        }
        surface.commit();
        self.frame_pending = true;
        self.dirty = false;
    }

    /// Buffer size in pixels at scale `f` (buffer pixels per surface unit).
    fn buffer_size(&self, f: f32) -> (i32, i32) {
        let (w, h) = self.size();
        ((w as f32 * f).round() as i32, (h as f32 * f).round() as i32)
    }

    /// The modifier combo armed now, as Qt bits: the mask the corner hints
    /// name real bindings for. A held Shift joins in (Ctrl+Shift+S can be a
    /// global shortcut). Fetch when it changes; the fetch is off-thread.
    fn refresh_shortcut_hints(&mut self) {
        let mask = if self.typing.command_modifier().is_some() {
            self.typing.mods().active().iter().fold(0, |mask, &code| mask | layout::qt_modifier(code))
        } else {
            0
        };
        if mask == self.shortcut_mask {
            return;
        }
        self.shortcut_mask = mask;
        self.shortcut_ready = false;
        self.shortcut_hints.clear();
        if mask == 0 {
            return;
        }
        // Every key with a mappable name: a Char key's unshifted glyph as a
        // Qt key (uppercase ASCII), and the special keys' own Qt codes.
        let mut keys = Vec::new();
        if let Some(km) = self.keymap.as_mut() {
            for row in self.rows.iter() {
                for key in row {
                    match key.kind {
                        Kind::Char => {
                            if let Some(c) = km.label(key.code, false, false).and_then(|g| g.chars().next()).filter(|c| c.is_ascii()) {
                                keys.push((key.code, c.to_ascii_uppercase() as i32));
                            }
                        }
                        _ => {
                            if let Some(qt) = layout::qt_key(key.code) {
                                keys.push((key.code, qt));
                            }
                        }
                    }
                }
            }
        }
        if !keys.is_empty() {
            kde::fetch_shortcuts(self.tx.clone(), mask, keys);
        }
    }

    /// The corner hint an armed command modifier gives `code`: its real
    /// global binding, if kglobalacceld knows one.
    fn shortcut_corner(&self, code: u16) -> Option<(String, Rgba)> {
        let cmd = self.typing.command_modifier()?;
        let p = self.palette();
        let color = if layout::is_super(cmd) { p.positive } else { p.command };
        self.shortcut_hints.iter().find(|(c, _)| *c == code).map(|(_, name)| (name.clone(), color))
    }

    /// Paint the whole keyboard, at scale `f`, into a cleared `pixmap`.
    fn paint(&mut self, pixmap: &mut PixmapMut, f: f32) {
        self.refresh_shortcut_hints();
        self.layout_hits();
        let p = self.palette();
        let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);

        // The dock is a solid panel: fully opaque, square at the edges,
        // side margins filled — it occludes, so it also owns the clicks.
        if self.docked() {
            self.renderer.fill_round_rect(pixmap, 0.0, 0.0, pw as f32, ph as f32, 0.0, Rgba(p.bg.0, p.bg.1, p.bg.2, 255));
        } else {
            let alpha = (self.config.opacity * 255.0) as u8;
            let bg = Rgba(p.bg.0, p.bg.1, p.bg.2, alpha);
            if let Some((left_end, right_start)) = self.split_panels() {
                self.renderer.fill_round_rect(pixmap, 0.0, 0.0, left_end * f, ph as f32, 12.0 * f, bg);
                self.renderer.fill_round_rect(pixmap, right_start * f, 0.0, (pw as f32 / f - right_start) * f, ph as f32, 12.0 * f, bg);
            } else {
                let (kx, kw) = self.key_area();
                self.renderer.fill_round_rect(pixmap, kx * f, 0.0, kw * f, ph as f32, 12.0 * f, bg);
            }
        }
        // key_preview: the pressed key's glyph floats above it, captured in
        // the loop and drawn after it so no other key covers the bubble.
        let mut preview: Option<(Rect, String)> = None;

        // Size text from the panel's row unit — a normal key's height.
        // Finding a row's rect instead picks up the emoji pane's tall
        // pad row (or a missing first row), which is how shared keys
        // ended up with a different font size there.
        let skipped = usize::from(!self.config.function_row && self.pane_active.is_none());
        let weight: f32 = self.rows.weights.iter().skip(skipped).sum::<f32>() + layout::STRIP_WEIGHT;
        let unit_h = (ph as f32 / f - 2.0 * layout::PAD) / weight;
        let font_px = self.font_px(f);
        // The session's launcher logo for the Super key, when the icon
        // theme has one — "Super" text is the fallback.
        let super_icon = self.icons.super_logo((unit_h * 0.62 * f).max(8.0) as u32);
        let shift = self.typing.shift_held();
        let caps = self.typing.caps();
        let layout_name = self.keymap.as_ref().map(|km| km.layout_name()).unwrap_or_default();

        for &(rect, target) in &self.hits.clone() {
            let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
            let hovered = self.hover == Some(target);
            let pressed = self.pressed == Some(target);
            let mut text_color = p.text;
            let mut small = false;
            let mut locked_outline = false;
            // A small glyph in the key's top-right corner: the shifted
            // character, or a Ctrl shortcut's name while Ctrl is armed.
            let mut corner: Option<(String, Rgba)> = None;
            // An armed or locked modifier keeps its colour while held or
            // hovered, so a long press shows its result at once.
            let mut keep_fill = false;
            // The strip's paste chip draws an icon next to its text.
            let mut chip = false;
            let (mut fill, label): (Rgba, String) = match target {
                Target::Key(r, i) => {
                    let key = self.rows[r][i].clone();
                    match &key.kind {
                        Kind::Resize | Kind::Blank | Kind::Header(_) => continue,
                        // A pane key types its own label — it is the glyph.
                        Kind::Text(text) => {
                            small = text.chars().count() > 1;
                            (p.key, text.clone())
                        }
                        Kind::Char => {
                            // The label is the shifted glyph when Shift or
                            // caps is on; the only corner hint is the
                            // long-press alternate (`hold_alternates`), which
                            // press-and-hold types even while shifted.
                            let label = self.keymap.as_mut().and_then(|km| km.label(key.code, shift, caps)).unwrap_or_default();
                            if !self.typing.symbols()
                                && let Some(cmd) = self.typing.command_modifier()
                            {
                                let is_super = layout::is_super(cmd);
                                // A real global binding wins; else a guess
                                // table, but only for a modifier that has
                                // one (Ctrl's usual names, and Super's until
                                // the live answer arrives).
                                corner = self.shortcut_corner(key.code);
                                if corner.is_none() && (layout::is_ctrl(cmd) || (is_super && !self.shortcut_ready)) {
                                    let base = self.keymap.as_mut().and_then(|km| km.label(key.code, false, false));
                                    corner = base.and_then(|base| {
                                        if is_super {
                                            layout::super_hint(&base).map(|hint| (hint.to_string(), p.positive))
                                        } else {
                                            layout::ctrl_hint(&base).map(|hint| (hint.to_string(), p.command))
                                        }
                                    });
                                }
                            } else if self.config.hold_alternates {
                                // The corner names the item a hold types —
                                // the first one not already a tap away.
                                let (items, hint_at) = self.alternates(key.code, Self::text_of(&key));
                                if let Some(hint) = hint_at.and_then(|at| items.get(at).map(|item| item.label.clone())) {
                                    corner = Some((hint.clone(), p.text_dim));
                                }
                            }
                            (p.key, label)
                        }
                        Kind::Space => {
                            small = true;
                            text_color = p.text_dim;
                            corner = self.shortcut_corner(key.code);
                            (p.key, layout_name.clone())
                        }
                        Kind::Special(label) => {
                            // An arrow's nav key is a hold away — the hint
                            // is always on, and uncoloured: it isn't a
                            // modifier pairing. While Fn is armed the key
                            // wears the nav name itself.
                            let func = self.typing.mods().is_active(layout::KEY_FN);
                            let nav = layout::nav_key(key.code);
                            if nav.is_some() {
                                if func {
                                    // Fn+arrow fires nav whether or not
                                    // arrow_nav holds it: the label tells.
                                    small = true;
                                    (p.key_special, layout::nav_label(key.code).to_string())
                                } else if self.config.arrow_nav {
                                    corner = Some((layout::nav_label(key.code).to_string(), p.text_dim));
                                    (p.key_special, label.to_string())
                                } else {
                                    (p.key_special, label.to_string())
                                }
                            } else {
                                small = label.chars().count() > 1;
                                corner = self.shortcut_corner(key.code);
                                // A URL field's Enter navigates — "go"
                                // stands for ⏎. (Search fields report
                                // `normal` on the wire; indistinguishable.)
                                let label: &str = if key.code == layout::KEY_ENTER && self.field_purpose == 5 { "→" } else { label };
                                (p.key_special, label.to_string())
                            }
                        }
                        Kind::Modifier(label) => {
                            // The ring promises the key stays on after release.
                            locked_outline = self.typing.mods().is_locked(key.code)
                                && !self.other_fingers.iter().any(|&(_, held)| held == Some(key.code));
                            let active = self.typing.mods().is_active(key.code);
                            keep_fill = active;
                            if active {
                                text_color = p.on_accent;
                            }
                            // Each modifier wears its own colour so the
                            // armed group reads at a glance.
                            let fill = if !active {
                                p.key_special
                            } else if layout::is_shift(key.code) {
                                p.accent
                            } else if layout::is_ctrl(key.code) {
                                p.command
                            } else if layout::is_super(key.code) {
                                p.positive
                            } else if key.code == layout::KEY_FN {
                                p.layer
                            } else {
                                p.notice
                            };
                            // Shift carries the caps-lock glyph — ⇧ armed,
                            // ⇪ locked — drawn as an icon since UI fonts
                            // often lack it. Where the Caps key's logo went.
                            let label = if layout::is_shift(key.code) {
                                if self.typing.mods().is_locked(key.code) { "⇪" } else { "⇧" }
                            } else {
                                *label
                            };
                            small = label.chars().count() > 1;
                            (fill, label.to_string())
                        }
                        Kind::Symbols => {
                            small = true;
                            if self.pane_lock {
                                // `abc` lets go of the pinned pad.
                                (p.key_special, "abc".to_string())
                            } else if self.typing.symbols() {
                                (p.key_special, "ABC".to_string())
                            } else {
                                // Two layers only — an adaptive pane
                                // (url, email, ...) IS the letters layer.
                                (p.key_special, "?123".to_string())
                            }
                        }
                        // A media row action — its theme icon is drawn
                        // after the match; this is the label fallback.
                        Kind::Action(action) => {
                            small = true;
                            (p.key_special, action.label().to_string())
                        }
                        // Jumps to another pane; label by destination.
                        // The lit one is the category the page shows.
                        Kind::Pane(name) => {
                            small = true;
                            let current = if self.pane_active.as_deref() == Some("emoji") {
                                // The lit nav key owns the row the window
                                // is scrolled to.
                                self.emoji_cat_at(self.emoji_scroll) == name
                            } else {
                                self.pane_active.as_deref().is_some_and(|p| p == name || p.starts_with(&format!("{name}-")))
                            };
                            if current {
                                text_color = p.on_accent;
                            }
                            (if current { p.accent } else { p.key_special }, layout::pane_label(name).to_string())
                        }
                    }
                }
                Target::Suggestion(i) => {
                    small = true;
                    // A running altcode previews its char in the strip.
                    let label = if i == self.chip_slot()
                        && let Some((code, kind, c)) = self.typing.alt_code()
                    {
                        match kind {
                            crate::typing::AltKind::Hex => format!("U+{code:04X} → {c}"),
                            _ => format!("{code} → {c}"),
                        }
                    } else if i == self.chip_slot()
                        && let Some(text) = self.clipboard_chip()
                    {
                        // The paste chip: icon + the copy's first line,
                        // ellipsized to the tile at the suggestions'
                        // size — text_centered would shrink it instead.
                        chip = true;
                        let line = text.lines().next().unwrap_or_default().trim().to_string();
                        let px = font_px * 0.72;
                        let avail = (w - h * 0.66 - 8.0 * f).max(0.0);
                        let ellip = self.renderer.text_width("…", px);
                        let mut preview: String = line.chars().take(48).collect();
                        let cut = preview.len() < line.len() || self.renderer.text_width(&preview, px) + ellip > avail;
                        while preview.len() > 1 && self.renderer.text_width(&preview, px) + ellip > avail {
                            preview.pop();
                        }
                        if cut {
                            preview.push('…');
                        }
                        if preview.is_empty() { "…".to_string() } else { preview }
                    } else {
                        self.visible_suggestion(i).cloned().unwrap_or_default()
                    };
                    (p.suggestion, label)
                }
                Target::Esc => {
                    small = true;
                    (p.key_special, "Esc".to_string())
                }
                Target::Move => (p.suggestion, "@move".to_string()),
                Target::Emoji => (p.key_special, "@smile".to_string()),
                // The emoji surfaces paint themselves, off their pad
                // targets' rects — grid cells by `paint_emoji`, the
                // rail's icons by `paint_rail`.
                Target::EmojiCell(..) | Target::EmojiCat(..) | Target::EmojiRail => continue,
                Target::Settings => (p.suggestion, "@gear".to_string()),
                Target::Clipboard => (p.suggestion, "@clipboard".to_string()),
                Target::Numpad => {
                    small = true;
                    // Lit while the pad family is up — locked or
                    // adaptive: the key says what the board's showing.
                    let lit = self.pane_active.as_deref().is_some_and(|p| p.starts_with("numpad"));
                    text_color = if lit { p.on_accent } else { p.text_dim };
                    (if lit { p.accent } else { p.suggestion }, "123".to_string())
                }
                Target::Resize => (p.suggestion, "@resize".to_string()),
                Target::Hide => {
                    text_color = p.text_dim;
                    (p.suggestion, "×".to_string())
                }
            };
            // Only typing keys preview, and only on the alpha layout —
            // panes spell their keys out already, and the alternates
            // popup takes over the spot above a held key.
            if pressed
                && !label.is_empty()
                && self.config.key_preview
                && self.pane_active.is_none()
                && self.popup.is_none()
                && let Target::Key(r, i) = target
                && matches!(self.rows[r][i].kind, Kind::Char | Kind::Text(_))
            {
                // The glyph the press commits, not the keycap: a spent
                // one-shot Shift already turned the label back — press
                // Shift, tap `/`, and ? is what types and previews.
                let glyph = match &self.press_typed {
                    Some((code, typed)) if *code == self.rows[r][i].code => typed.clone(),
                    _ => label.clone(),
                };
                preview = Some((rect, glyph));
            }
            let empty_suggestion = matches!(target, Target::Suggestion(_)) && label.is_empty();
            if pressed && !keep_fill {
                fill = p.key_pressed;
            } else if hovered && !empty_suggestion && !keep_fill {
                fill = p.key_hover;
            }
            self.renderer.fill_round_rect(pixmap, x, y, w, h, 6.0 * f, fill);
            if locked_outline {
                // Locked modifier: a bright ring inside the key.
                let inset = 2.0 * f;
                self.renderer.stroke_round_rect(
                    pixmap,
                    x + inset,
                    y + inset,
                    w - 2.0 * inset,
                    h - 2.0 * inset,
                    5.0 * f,
                    2.0 * f,
                    p.on_accent,
                );
            }
            if hovered && !empty_suggestion {
                self.renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 6.0 * f, 1.0 * f, p.accent);
            }
            if label == "Super"
                && let Some(icon) = &super_icon
            {
                let ix = x + (w - icon.width() as f32) / 2.0;
                let iy = y + (h - icon.height() as f32) / 2.0;
                self.renderer.blit(pixmap, icon, ix, iy);
                continue;
            }
            // Media row keys prefer the theme's icon, label as fallback —
            // an action's names, or the code's table for a plain key. The
            // `fn` row (and any armed-Fn swap of it) is all text.
            let media_shown = self.config.function_row_mode == "media" && !self.fn_armed;
            if let Target::Key(r, i) = target {
                let names: Vec<String> = match &self.rows[r][i].kind {
                    Kind::Action(action) => action.icon_names().into_iter().map(str::to_string).collect(),
                    _ if r == 0 && media_shown => layout::media_icon(self.rows[r][i].code)
                        .map(|names| names.iter().map(|s| s.to_string()).collect())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                if let Some(icon) = self.icons.any(&refs, (h * 0.62) as u32) {
                    let ix = x + (w - icon.width() as f32) / 2.0;
                    let iy = y + (h - icon.height() as f32) / 2.0;
                    self.renderer.blit(pixmap, icon, ix, iy);
                    continue;
                }
            }
            if chip {
                // The paste chip: the clipboard icon at the left edge,
                // the copied text's first line beside it.
                let iw = h * 0.66;
                self.draw_icon(pixmap, "@clipboard", x + 2.0 * f, y, iw, h, f, fill, text_color);
                let px = font_px * 0.72;
                self.renderer.text_centered(pixmap, &label, x + iw + (w - iw) / 2.0, y + h / 2.0, w - iw - 4.0 * f, px, text_color);
                continue;
            }
            let icon_drawn = self.draw_icon(pixmap, &label, x, y, w, h, f, fill, text_color);
            if !icon_drawn && !label.is_empty() {
                // A shipped emoji SVG beats the font's missing glyph.
                let ep = (w.min(h) * 0.8) as u32;
                if let Some(img) = self.icons.emoji(&label, ep) {
                    let (iw, ih) = (img.width() as f32, img.height() as f32);
                    self.renderer.blit(pixmap, img, x + (w - iw) / 2.0, y + (h - ih) / 2.0);
                } else {
                    let px = if small { font_px * 0.72 } else { font_px };
                    self.renderer.text_centered(pixmap, &label, x + w / 2.0, y + h / 2.0, w - 6.0 * f, px, text_color);
                }
            }
            if let Some((hint, color)) = &corner {
                let px = font_px * 0.42;
                self.renderer.text_centered(pixmap, hint, x + w - w * 0.2, y + px * 0.72, w * 0.36, px, *color);
            }
        }

        // The emoji window: the grid painted flat into a clipped sheet at
        // the (fractional) scroll offset, then the scrollbar over it —
        // and the category rail beside it, its own scrollable surface.
        if self.pane_active.as_deref() == Some("emoji")
            && let Some(win) = self.emoji_window()
        {
            self.paint_emoji(pixmap, win, f, &p);
            if let Some(rail) = self.emoji_rail() {
                self.paint_rail(pixmap, rail, f, &p);
            }
            let max = self.emoji_max_scroll();
            if max > 0.0 {
                let span = win.h * f;
                let bar_h = (span * EMOJI_VIS / self.emoji_total).max(14.0 * f);
                let y = win.y * f + (self.emoji_scroll / max) as f32 * (span - bar_h);
                self.renderer.fill_round_rect(pixmap, (win.x + win.w) * f - 3.0 * f, y, 3.0 * f, bar_h, 1.5 * f, p.text_dim);
            }
        }

        // The key-press preview bubble: floats above the key, its bottom
        // edge overlapping the key's top. It can't leave the surface, so
        // the top row's bubble comes out shorter — GBoard clips the same.
        if let Some((rect, label)) = preview {
            let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
            let bh = (h * 1.4).min(y - 4.0 * f);
            let bw = (w * 1.15).max(font_px * 1.6);
            let bx = (x + w / 2.0 - bw / 2.0).clamp(2.0 * f, pw as f32 - bw - 2.0 * f);
            let by = y + h * 0.08 - bh;
            self.renderer.fill_round_rect(pixmap, bx, by, bw, bh, 8.0 * f, p.suggestion);
            self.renderer.stroke_round_rect(pixmap, bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
            self.renderer.text_centered(pixmap, &label, bx + bw / 2.0, by + bh / 2.0, bw - 8.0 * f, bh * 0.55, p.text);
        }

        // The alternates popup: a strip of cells floating above its key.
        if let Some((rect, cell)) = self.popup_strip() {
            let popup = self.popup.as_ref().unwrap();
            let (items, selected) = (popup.items.clone(), popup.selected);
            let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
            self.renderer.fill_round_rect(pixmap, x, y, w, h, 8.0 * f, p.suggestion);
            self.renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
            for (i, item) in items.iter().enumerate() {
                let selected = selected == Some(i);
                let cx = x + cell * f * (i as f32 + 0.5);
                if selected {
                    self.renderer.fill_round_rect(
                        pixmap,
                        x + cell * f * i as f32 + 1.5 * f,
                        y + 2.0 * f,
                        cell * f - 3.0 * f,
                        h - 4.0 * f,
                        6.0 * f,
                        p.accent,
                    );
                }
                let color = if selected { p.on_accent } else { p.text };
                self.renderer.text_centered(pixmap, &item.label, cx, y + h / 2.0, cell * f - 4.0 * f, font_px * 0.9, color);
            }
        }

        // The layout switcher: a strip of mode glyphs by the move grip —
        // the active one stays lit.
        if let Some((rect, cell)) = self.mode_menu_rect() {
            let selected = self.mode_menu.as_ref().unwrap().selected;
            let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
            self.renderer.fill_round_rect(pixmap, x, y, w, h, 8.0 * f, p.suggestion);
            self.renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
            for (i, (mode, split, glyph)) in MODE_MENU.iter().enumerate() {
                // The mode already on keeps its cell lit.
                let lit = (*mode, *split) == (self.config.mode.as_str(), self.config.split) || selected == Some(i);
                let color = if lit { p.on_accent } else { p.text };
                if lit {
                    self.renderer.fill_round_rect(
                        pixmap,
                        x + cell * f * i as f32 + 1.5 * f,
                        y + 2.0 * f,
                        cell * f - 3.0 * f,
                        h - 4.0 * f,
                        6.0 * f,
                        p.accent,
                    );
                }
                self.draw_icon(pixmap, glyph, x + cell * f * i as f32, y, cell * f, h, f, p.suggestion, color);
            }
        }

        // The clipboard picker: a column of recent copies under the
        // strip key — a row tap pastes the whole item. Text wraps to
        // three lines so the copy reads whole, not just its start.
        if let Some((rect, line_h, max_scroll, rows)) = self.clip_menu_layout() {
            let (x, y, w, h) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
            self.renderer.fill_round_rect(pixmap, x, y, w, h, 8.0 * f, p.suggestion);
            // Rows draw into a sub-pixmap the box's size, shifted by the
            // scroll — a row straddling an edge clips against it, like
            // the emoji window's grid does.
            if let Some(mut sub) = Pixmap::new(w.round().max(1.0) as u32, h.round().max(1.0) as u32) {
                let mut sub = sub.as_mut();
                let mut ry = layout::PAD * 0.75 * f - self.clip_scroll * f;
                for (i, (lines, rh)) in rows.iter().enumerate() {
                    if i > 0 {
                        let dy = ry - layout::PAD * 0.5 * f;
                        self.renderer.line(&mut sub, (6.0 * f, dy), (w - 6.0 * f, dy), 1.5 * f, p.text_dim);
                    }
                    if self.clip_down == Some(i) {
                        self.renderer.fill_round_rect(
                            &mut sub,
                            2.0 * f,
                            ry - layout::PAD * 0.4 * f,
                            w - 4.0 * f,
                            rh * f - layout::PAD * 0.7 * f,
                            4.0 * f,
                            p.key_hover,
                        );
                    }
                    let ink = if self.clip_menu.as_ref().is_some_and(|v| v.is_empty()) { p.text_dim } else { p.text };
                    for line in lines {
                        self.renderer.text(
                            &mut sub,
                            line,
                            CLIP_PAD * f,
                            ry + line_h * f / 2.0,
                            w - CLIP_PAD * 2.0 * f,
                            font_px * CLIP_FONT,
                            ink,
                        );
                        ry += line_h * f;
                    }
                    ry += (rh - lines.len() as f32 * line_h) * f;
                }
                pixmap.draw_pixmap(
                    x.round() as i32,
                    y.round() as i32,
                    sub.as_ref(),
                    &tiny_skia::PixmapPaint::default(),
                    tiny_skia::Transform::identity(),
                    None,
                );
            }
            self.renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
            // The scrollbar: thumb sized to the visible share, on the
            // right edge — only while the list runs past the box.
            if max_scroll > 0.0 {
                let content = h + max_scroll * f;
                let track = h - 12.0 * f;
                let bar_h = (track * h / content).clamp(10.0 * f, track);
                let by = y + 6.0 * f + self.clip_scroll * f / (max_scroll * f) * (track - bar_h);
                self.renderer.fill_round_rect(pixmap, x + w - 5.0 * f, by, 3.0 * f, bar_h, 1.5 * f, p.text_dim);
            }
        }
        // The tour card draws last, over everything: a ring around its
        // anchor with a tail down to the card, then the card itself.
        if let Some(step) = self.tutorial
            && let Some(t) = self.tutorial_layout()
        {
            let (x, y, w, h) = (t.card.x * f, t.card.y * f, t.card.w * f, t.card.h * f);
            if let Some(a) = t.anchor {
                let g = 3.0 * f;
                self.renderer.stroke_round_rect(
                    pixmap,
                    a.x * f - g,
                    a.y * f - g,
                    a.w * f + 2.0 * g,
                    a.h * f + 2.0 * g,
                    6.0 * f,
                    1.5 * f,
                    p.accent,
                );
                // The tail: a wedge from the card's near edge to the ring.
                let ax = (a.x + a.w / 2.0).clamp(t.card.x + 16.0, t.card.x + t.card.w - 16.0) * f;
                let points = if t.below {
                    [(ax - 7.0 * f, y), (ax + 7.0 * f, y), (ax, (a.y + a.h) * f + g)]
                } else {
                    [(ax - 7.0 * f, y + h), (ax + 7.0 * f, y + h), (ax, a.y * f - g)]
                };
                self.renderer.fill_polygon(pixmap, &points, p.suggestion);
            }
            self.renderer.fill_round_rect(pixmap, x, y, w, h, 8.0 * f, p.suggestion);
            self.renderer.stroke_round_rect(pixmap, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 8.0 * f, 1.0 * f, p.text_dim);
            let inner = (t.card.w - TOUR_PAD * 2.0) * f;
            self.renderer.text(pixmap, TUTORIAL[step].title, (t.card.x + TOUR_PAD) * f, t.title_y * f, inner, font_px * TOUR_TITLE, p.text);
            for (i, line) in t.body.iter().enumerate() {
                self.renderer.text(
                    pixmap,
                    line,
                    (t.card.x + TOUR_PAD) * f,
                    (t.body_y + i as f32 * t.body_lh) * f,
                    inner,
                    font_px * TOUR_BODY,
                    p.text,
                );
            }
            let last = step == TUTORIAL.len() - 1;
            let next = if matches!(TUTORIAL[step].anchor, TutorialAnchor::LoginScreen) {
                "Turn on"
            } else if last {
                "Done"
            } else {
                "Next"
            };
            for (rect, label, armed) in [
                (t.skip, "Skip", self.tutorial_press == Some(TutorialBtn::Skip)),
                (t.next, next, self.tutorial_press == Some(TutorialBtn::Next)),
            ] {
                let (bx, by, bw, bh) = (rect.x * f, rect.y * f, rect.w * f, rect.h * f);
                self.renderer.fill_round_rect(pixmap, bx, by, bw, bh, 6.0 * f, if armed { p.key_hover } else { p.key_special });
                self.renderer.text_centered(pixmap, label, bx + bw / 2.0, by + bh / 2.0, bw - 8.0 * f, font_px * TOUR_BODY, p.text);
            }
        }
    }

    /// Vector icons for labels the UI font may not have. True if drawn.
    /// `bg` is what the button was painted with — the gear's hole needs it;
    /// `ink` is the label's colour, so an armed Shift's arrow matches.
    #[allow(clippy::too_many_arguments)]
    fn draw_icon(&mut self, pixmap: &mut PixmapMut, label: &str, x: f32, y: f32, w: f32, h: f32, f: f32, bg: Rgba, ink: Rgba) -> bool {
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let r = (w.min(h) * 0.18).max(4.0 * f);
        let p = self.palette();
        let color = p.text;
        let dim = p.text_dim;
        match label {
            "⇧" | "⇪" => {
                // A thick up-arrow. Locked (⇪) leaves room for the bar
                // underneath that marks caps.
                let (neck, bot) = if label == "⇪" { (cy - r * 0.05, cy + r * 0.35) } else { (cy + r * 0.02, cy + r * 0.82) };
                let (head_hw, stem_hw) = (r * 0.72, r * 0.34);
                self.renderer.fill_polygon(
                    pixmap,
                    &[
                        (cx, cy - r),
                        (cx + head_hw, neck),
                        (cx + stem_hw, neck),
                        (cx + stem_hw, bot),
                        (cx - stem_hw, bot),
                        (cx - stem_hw, neck),
                        (cx - head_hw, neck),
                    ],
                    ink,
                );
                if label == "⇪" {
                    self.renderer.fill_round_rect(pixmap, cx - r * 0.62, cy + r * 0.58, r * 1.24, r * 0.26, r * 0.13, ink);
                }
            }
            "⌫" | "⌦" => {
                // A keycap-shaped delete: the point aims at the text it
                // erases — left for Backspace, right for Del — with an
                // × cut out in the key's own fill colour.
                let s = if label == "⌫" { 1.0f32 } else { -1.0 };
                let (top, bot) = (cy - r * 0.7, cy + r * 0.7);
                let (flat, tipx) = (cx + s * r * 0.95, cx - s * r * 0.95);
                self.renderer.fill_polygon(
                    pixmap,
                    &[(cx - s * r * 0.3, top), (flat, top), (flat, bot), (cx - s * r * 0.3, bot), (tipx, cy)],
                    color,
                );
                let (xa, xb) = (cx + s * r * 0.05, cx + s * r * 0.55);
                self.renderer.line(pixmap, (xa, cy - r * 0.25), (xb, cy + r * 0.25), 1.6 * f, bg);
                self.renderer.line(pixmap, (xa, cy + r * 0.25), (xb, cy - r * 0.25), 1.6 * f, bg);
            }
            "⏎" => {
                // Return: drops down the right, turns back left into a head.
                let (stem_x, bot) = (cx + r * 0.45, cy + r * 0.3);
                self.renderer.line(pixmap, (stem_x, cy - r * 0.85), (stem_x, bot), 1.8 * f, color);
                self.renderer.line(pixmap, (stem_x, bot), (cx - r * 0.55, bot), 1.8 * f, color);
                self.renderer.fill_polygon(
                    pixmap,
                    &[(cx - r * 0.9, bot), (cx - r * 0.4, bot - r * 0.4), (cx - r * 0.4, bot + r * 0.4)],
                    color,
                );
            }
            "⇥" => {
                // Tab: a right arrow ending at a stop bar.
                self.renderer.line(pixmap, (cx - r * 0.75, cy), (cx + r * 0.35, cy), 1.8 * f, color);
                self.renderer.fill_polygon(
                    pixmap,
                    &[(cx + r * 0.6, cy), (cx + r * 0.15, cy - r * 0.4), (cx + r * 0.15, cy + r * 0.4)],
                    color,
                );
                self.renderer.line(pixmap, (cx + r * 0.75, cy - r * 0.55), (cx + r * 0.75, cy + r * 0.55), 1.8 * f, color);
            }
            "↑" => self.renderer.fill_polygon(pixmap, &[(cx, cy - r), (cx + r, cy + r * 0.6), (cx - r, cy + r * 0.6)], color),
            "↓" => self.renderer.fill_polygon(pixmap, &[(cx, cy + r), (cx + r, cy - r * 0.6), (cx - r, cy - r * 0.6)], color),
            "←" => self.renderer.fill_polygon(pixmap, &[(cx - r, cy), (cx + r * 0.6, cy - r), (cx + r * 0.6, cy + r)], color),
            "→" => self.renderer.fill_polygon(pixmap, &[(cx + r, cy), (cx - r * 0.6, cy - r), (cx - r * 0.6, cy + r)], color),
            "@move" => {
                // Crossed arrows — the grip drags in any direction.
                let (head_len, head_half) = (r * 0.5, r * 0.34);
                for (dx, dy) in [(0.0f32, -1.0f32), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                    let tip = (cx + dx * r, cy + dy * r);
                    let base = (tip.0 - dx * head_len, tip.1 - dy * head_len);
                    let (px, py) = (-dy, dx);
                    self.renderer.fill_polygon(
                        pixmap,
                        &[tip, (base.0 + px * head_half, base.1 + py * head_half), (base.0 - px * head_half, base.1 - py * head_half)],
                        dim,
                    );
                }
                self.renderer.line(pixmap, (cx, cy - r * 0.55), (cx, cy + r * 0.55), 1.6 * f, dim);
                self.renderer.line(pixmap, (cx - r * 0.55, cy), (cx + r * 0.55, cy), 1.6 * f, dim);
            }
            "@smile" => {
                // A smiley outline — ring, two eyes, an arc.
                self.renderer.stroke_round_rect(pixmap, cx - r * 0.85, cy - r * 0.85, r * 1.7, r * 1.7, r * 0.85, 1.6 * f, dim);
                self.renderer.fill_round_rect(pixmap, cx - r * 0.42, cy - r * 0.3, r * 0.22, r * 0.22, r * 0.11, dim);
                self.renderer.fill_round_rect(pixmap, cx + r * 0.2, cy - r * 0.3, r * 0.22, r * 0.22, r * 0.11, dim);
                self.renderer.fill_polygon(
                    pixmap,
                    &[
                        (cx - r * 0.4, cy + r * 0.12),
                        (cx + r * 0.4, cy + r * 0.12),
                        (cx + r * 0.28, cy + r * 0.42),
                        (cx - r * 0.28, cy + r * 0.42),
                    ],
                    dim,
                );
            }
            "@search" => {
                // A spyglass: the ring is a round-capped stroke, the
                // handle a diagonal line off its edge. On a URL/search
                // field's Enter — "go".
                let d = r * 1.1;
                let (lx, ly) = (cx - d * 0.65, cy - d * 0.68);
                self.renderer.stroke_round_rect(pixmap, lx, ly, d, d, d / 2.0, 1.9 * f, dim);
                let s = std::f32::consts::FRAC_1_SQRT_2;
                let (hx, hy) = (lx + d / 2.0 + s * d * 0.42, ly + d / 2.0 + s * d * 0.42);
                self.renderer.line(pixmap, (hx, hy), (hx + r * 0.42, hy + r * 0.42), 2.1 * f, dim);
            }
            "@float" => {
                // A floating window: outlined box with a title line.
                let (bw, bh) = (r * 1.5, r * 1.1);
                self.renderer.stroke_round_rect(pixmap, cx - bw / 2.0, cy - bh / 2.0, bw, bh, r * 0.18, 1.6 * f, ink);
                self.renderer.line(
                    pixmap,
                    (cx - bw / 2.0, cy - bh / 2.0 + bh * 0.3),
                    (cx + bw / 2.0, cy - bh / 2.0 + bh * 0.3),
                    1.2 * f,
                    ink,
                );
            }
            "@dock" => {
                // A bar at the screen's bottom edge.
                let (bw, bh) = (r * 1.5, r * 1.1);
                self.renderer.stroke_round_rect(pixmap, cx - bw / 2.0, cy - bh / 2.0, bw, bh, r * 0.18, 1.6 * f, ink);
                self.renderer.fill_round_rect(pixmap, cx - bw / 2.0 + bw * 0.08, cy + bh * 0.12, bw * 0.84, bh * 0.3, bh * 0.08, ink);
            }
            "@split" => {
                // Two thumb clusters at the screen's bottom corners.
                let (bw, bh) = (r * 1.5, r * 1.1);
                self.renderer.stroke_round_rect(pixmap, cx - bw / 2.0, cy - bh / 2.0, bw, bh, r * 0.18, 1.6 * f, ink);
                for side in [-1.0f32, 1.0] {
                    let bx = cx + side * bw * 0.08 + if side < 0.0 { -bw * 0.36 } else { 0.0 };
                    self.renderer.fill_round_rect(pixmap, bx, cy + bh * 0.12, bw * 0.32, bh * 0.3, bh * 0.08, ink);
                }
            }
            "@fsplit" => {
                // The floating split: two thumb clusters off the dock,
                // a see-through middle between them.
                let (bw, bh) = (r * 1.5, r * 1.1);
                for side in [-1.0f32, 1.0] {
                    let bx = cx + side * bw * 0.08 + if side < 0.0 { -bw * 0.36 } else { 0.0 };
                    self.renderer.stroke_round_rect(pixmap, bx, cy - bh * 0.35, bw * 0.32, bh * 0.7, bh * 0.1, 1.6 * f, ink);
                }
            }
            "@resize" => {
                // Two-headed diagonal arrow (top-left to bottom-right), matching
                // the resize cursor and the corner the grip moves.
                let s = std::f32::consts::FRAC_1_SQRT_2;
                let (head_len, head_half) = (r * 0.75, r * 0.45);
                for sign in [-1.0f32, 1.0] {
                    let (dx, dy) = (sign * s, sign * s); // direction toward this tip
                    let tip = (cx + sign * r, cy + sign * r);
                    let base = (tip.0 - dx * head_len, tip.1 - dy * head_len);
                    let (px, py) = (-dy, dx); // perpendicular
                    self.renderer.fill_polygon(
                        pixmap,
                        &[tip, (base.0 + px * head_half, base.1 + py * head_half), (base.0 - px * head_half, base.1 - py * head_half)],
                        dim,
                    );
                }
                let inset = head_len * s * 0.9;
                self.renderer.line(pixmap, (cx - r + inset, cy - r + inset), (cx + r - inset, cy + r - inset), 1.6 * f, dim);
            }
            "@clipboard" => {
                // Plasma's symbolic icon first — the statusbar's own —
                // tinted to the strip's dim ink (it rasterizes
                // `currentColor` black); the full-color app icon, then a
                // drawn one.
                let ep = (r * 2.0).max(8.0) as u32;
                if let Some(icon) = self.icons.any(&["klipper-symbolic", "edit-paste-symbolic"], ep) {
                    let (iw, ih) = (icon.width() as f32, icon.height() as f32);
                    self.renderer.blit_tinted(pixmap, icon, x + (w - iw) / 2.0, y + (h - ih) / 2.0, dim);
                } else if let Some(icon) = self.icons.any(&["klipper", "edit-paste"], ep) {
                    let (iw, ih) = (icon.width() as f32, icon.height() as f32);
                    self.renderer.blit_tinted(pixmap, icon, x + (w - iw) / 2.0, y + (h - ih) / 2.0, dim);
                } else {
                    let (bw, bh) = (r * 1.15, r * 1.55);
                    let (bx, by) = (cx - bw / 2.0, cy - bh / 2.0 + r * 0.12);
                    self.renderer.stroke_round_rect(pixmap, bx, by, bw, bh, r * 0.18, 1.5 * f, dim);
                    self.renderer.fill_round_rect(pixmap, cx - r * 0.3, by - r * 0.22, r * 0.6, r * 0.3, r * 0.12, dim);
                    self.renderer.line(pixmap, (bx + bw * 0.24, cy), (bx + bw * 0.76, cy), 1.4 * f, dim);
                    self.renderer.line(pixmap, (bx + bw * 0.24, cy + bh * 0.28), (bx + bw * 0.76, cy + bh * 0.28), 1.4 * f, dim);
                }
            }
            "@gear" => {
                // A cogwheel: eight trapezoid teeth, an octagon body, a
                // hole — drawn dim like the strip's other utilities.
                let octagon = |r: f32, rot: f32| -> Vec<(f32, f32)> {
                    (0..8)
                        .map(|k| {
                            let a = rot + k as f32 * std::f32::consts::FRAC_PI_4;
                            (cx + r * a.cos(), cy + r * a.sin())
                        })
                        .collect()
                };
                let (inner, outer, wi, wo) = (r * 0.5, r * 1.05, r * 0.22, r * 0.15);
                for k in 0..8 {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4;
                    let (dx, dy) = (a.cos(), a.sin());
                    let (px, py) = (-dy, dx);
                    self.renderer.fill_polygon(
                        pixmap,
                        &[
                            (cx + dx * outer - px * wo, cy + dy * outer - py * wo),
                            (cx + dx * outer + px * wo, cy + dy * outer + py * wo),
                            (cx + dx * inner + px * wi, cy + dy * inner + py * wi),
                            (cx + dx * inner - px * wi, cy + dy * inner - py * wi),
                        ],
                        dim,
                    );
                }
                self.renderer.fill_polygon(pixmap, &octagon(r * 0.72, std::f32::consts::FRAC_PI_8), dim);
                self.renderer.fill_polygon(pixmap, &octagon(r * 0.32, 0.0), bg);
            }
            "☺" => {
                // The emoji key: a solid smiley — circle face with the eyes
                // and smile cut back out in the key's own fill, like ⌫.
                let n_gon = |rad: f32, n: usize, ox: f32, oy: f32| -> Vec<(f32, f32)> {
                    (0..n)
                        .map(|k| {
                            let a = k as f32 * std::f32::consts::TAU / n as f32;
                            (cx + ox + rad * a.cos(), cy + oy + rad * a.sin())
                        })
                        .collect()
                };
                self.renderer.fill_polygon(pixmap, &n_gon(r, 20, 0.0, 0.0), color);
                self.renderer.fill_polygon(pixmap, &n_gon(r * 0.15, 8, -r * 0.38, -r * 0.3), bg);
                self.renderer.fill_polygon(pixmap, &n_gon(r * 0.15, 8, r * 0.38, -r * 0.3), bg);
                // The smile: a crescent swept across the lower face.
                let (ro, ri, oy) = (r * 0.62, r * 0.4, r * 0.1);
                let arc = |rad: f32, rev: bool| -> Vec<(f32, f32)> {
                    (0..=8)
                        .map(|i| {
                            let i = if rev { 8 - i } else { i };
                            let a = (30.0 + i as f32 * 15.0).to_radians();
                            (cx + rad * a.cos(), cy + oy + rad * a.sin())
                        })
                        .collect()
                };
                let mut smile = arc(ro, false);
                smile.extend(arc(ri, true));
                self.renderer.fill_polygon(pixmap, &smile, bg);
            }
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------ pointer

    fn on_press(&mut self, button: u32) {
        // Only the grip moves the keyboard — a finger that lands between
        // keys or on the border is just a miss.
        if button == BTN_MIDDLE {
            return;
        }
        // The tour is modal: every press is swallowed; only the card's
        // buttons arm, to commit on release.
        if self.tutorial.is_some() {
            self.press_at = self.pointer_pos;
            self.tutorial_press = self.tutorial_button(self.pointer_pos);
            self.dirty = true;
            return;
        }
        // The clipboard picker consumes its presses: a row arms and the
        // release pastes it (a drag converts to a scroll); a press
        // outside the box dismisses — consumed either way.
        if self.clip_menu.is_some() {
            self.press_at = self.pointer_pos;
            self.clip_down = self.clip_cell(self.pointer_pos);
            let (px, py) = (self.pointer_pos.0 as f32, self.pointer_pos.1 as f32);
            if self.clip_menu_layout().is_some_and(|(r, ..)| !r.contains(px, py)) {
                self.clip_menu = None;
                self.clip_down = None;
            }
            self.dirty = true;
            return;
        }
        // The layout switcher is a persistent popup: pressing a cell
        // arms it (its only highlight), releasing applies; pressing
        // anywhere else dismisses — the press is consumed either way.
        if self.mode_menu.is_some() {
            self.mode_menu = self.mode_cell(self.pointer_pos).map(|i| ModeMenu { selected: Some(i) });
            self.dirty = true;
            return;
        }
        let Some(target) = self.hit(self.pointer_pos) else {
            return;
        };
        self.press_typed = None;
        // On the lock screen KWin places the keyboard and shows or hides it:
        // the grip, the resize corner and × do nothing there.
        if self.locked()
            && matches!(target, Target::Move | Target::Resize | Target::Hide | Target::Settings | Target::Numpad | Target::Clipboard)
        {
            return;
        }
        self.pressed = Some(target);
        self.press_at = self.pointer_pos;
        self.dirty = true;
        match target {
            Target::Key(r, i) => {
                let right = button == BTN_RIGHT;
                let kind = self.rows[r][i].kind.clone();
                // Every other key's output ticks in send(); a tap-cycling
                // modifier emits nothing for it to tick on, so tick on press.
                if matches!(kind, Kind::Modifier(_)) && self.typing.tap_cycles(self.rows[r][i].code) {
                    self.feedback.tick();
                }
                // A modifier acts on release (a click) or once held (a long
                // press). A right click is a long press without the wait.
                if matches!(kind, Kind::Modifier(_)) {
                    if right {
                        let out = self.typing.long_press(self.rows[r][i].code);
                        self.send(out);
                    } else {
                        self.start_hold(r, i, HoldKind::Modifier);
                    }
                    return;
                }
                // The "?123"/"ABC" key flips the layer on press, like Esc;
                // a pane key jumps to its named pane.
                if matches!(kind, Kind::Symbols | Kind::Pane(_)) {
                    if !right {
                        self.feedback.tick();
                        match &kind {
                            Kind::Symbols => {
                                if self.pane_lock {
                                    // `abc` lets go of the pinned pad —
                                    // the field's own kind may still
                                    // want it, like any adaptive `abc`.
                                    self.pane_lock = false;
                                    self.adaptive_off = self.adaptive_pane().is_some();
                                    self.typing.set_symbols(false);
                                    self.sync_layout();
                                    return;
                                }
                                self.pane_name = self.preset_pane();
                            }
                            // "?123" means the symbols pane — the configured
                            // preset, not literally symbols.txt.
                            Kind::Pane(name) if name == "symbols" => self.pane_name = self.preset_pane(),
                            // Emoji nav keys slide the scroll window to the
                            // category's section; the pane stays "emoji".
                            Kind::Pane(name) if name == "emoji" => {
                                self.pane_name = "emoji".to_string();
                                self.emoji_scroll = 0.0;
                            }
                            Kind::Pane(name) if name.starts_with("emoji-") => {
                                self.pane_name = "emoji".to_string();
                                self.emoji_scroll = self.cat_start(name).min(self.emoji_max_scroll());
                            }
                            // Under the pad's lock a pane jump stays
                            // inside the family — `sym` and `pad` flip
                            // between the digits and their symbols page.
                            Kind::Pane(name) if self.pane_lock => self.lock_pane = name.clone(),
                            Kind::Pane(name) => self.pane_name = name.clone(),
                            _ => {}
                        }
                        let (out, _) = self.compute_key(r, i, false);
                        self.send(out);
                    }
                    return;
                }
                // Right-click means Shift on a character.
                if right && kind != Kind::Char {
                    return;
                }
                // spacebar_cursor: holding it slides the text cursor, so its
                // space is typed only if the press ends as a tap.
                if !right && kind == Kind::Space && self.config.spacebar_cursor {
                    self.start_hold(r, i, HoldKind::Cursor);
                    return;
                }
                // Fn + an arrow is its nav key directly — Fn+← is Home,
                // Fn+→ is End, ↑/↓ are PgUp/PgDn. A one-shot arm is
                // consumed so the nav arrives clean; it repeats if held.
                if !right
                    && let Some(nav) = layout::nav_key(self.rows[r][i].code)
                    && self.typing.mods().is_active(layout::KEY_FN)
                {
                    self.typing.mods_mut().consume(layout::KEY_FN);
                    self.send(vec![Output::Key { code: nav, held: vec![] }]);
                    self.start_repeat_code(nav);
                    return;
                }
                // Check before perform_key consumes one-shot modifiers.
                // A held Ctrl+C must not turn into a stream of plain c's.
                let repeat = !right && !self.typing.mods().has_one_shot() && layout::REPEAT_KEYS.contains(&self.rows[r][i].code);
                // Arrows defer like characters: their hold opens the nav
                // popup (Home slides off ←) instead of repeating.
                let nav = !right && self.config.arrow_nav && layout::nav_key(self.rows[r][i].code).is_some();
                // backspace_swipe: the first word goes at deadzone + distance.
                if self.config.backspace_swipe && self.rows[r][i].code == layout::KEY_BACKSPACE {
                    let step = self.config.backspace_swipe_distance as f64;
                    let next_x = self.pointer_pos.0 - self.config.swipe_deadzone as f64 - step;
                    self.backspace_slide = Some((next_x, step));
                }
                // compute_key's sync_layout can rebuild rows, so the code
                // is read first; the preview names `typed` because the
                // one-shot Shift that produced it is already spent.
                let code = self.rows[r][i].code;
                let (out, typed) = self.compute_key(r, i, right);
                self.press_typed = typed.as_ref().filter(|t| !t.is_empty()).map(|t| (code, t.clone()));
                // Any key that types text holds its output until the
                // release: on the key commits, a hold opens the popup —
                // or keeps waiting when there are no alternates — and a
                // slide off escapes. The field never takes a letter back.
                let deferred = !right && (typed.as_deref().is_some_and(|t| !t.is_empty()) || nav);
                dlog(format!("press {}: typed={typed:?} deferred={deferred}", self.rows[r][i].code));
                if deferred {
                    // Tick for the press itself; the commit stays quiet.
                    self.feedback.tick();
                    self.start_hold(r, i, HoldKind::Popup(PendingPress { typed: typed.unwrap_or_default(), outputs: out }));
                } else {
                    self.send(out);
                    if repeat {
                        self.start_repeat(r, i);
                    }
                }
            }
            // A cell in the emoji grid: a tap's output holds back until
            // the release (slide off is an escape); a drag scrolls.
            Target::EmojiCell(gr, i) if button == BTN_LEFT => {
                if let Kind::Text(t) = self.emoji_grid[gr][i].kind.clone() {
                    self.feedback.tick();
                    self.start_hold(gr, i, HoldKind::Emoji(PendingPress { typed: t.clone(), outputs: vec![Output::Text(t)] }));
                }
            }
            Target::Suggestion(i) if button == BTN_LEFT => {
                if i == self.chip_slot() && self.typing.alt_code().is_none() && self.clipboard_chip().is_some() {
                    // The chip pastes, then goes away — GBoard's cue.
                    let text = self.clipboard.take().map(|(text, _)| text).unwrap_or_default();
                    self.cancel_clipboard_timer();
                    self.dirty = true;
                    self.send(vec![Output::Text(text)]);
                } else {
                    self.accept_suggestion(i);
                }
            }
            Target::Esc if button == BTN_LEFT => {
                let out = self.typing.key(&layout::ESC, false, self.keymap.as_mut());
                self.send(out);
            }
            Target::EmojiCat(name) if button == BTN_LEFT => {
                // The jump waits for the release: a drag off the icon
                // scrolls the rail instead.
                self.feedback.tick();
                self.start_hold(0, 0, HoldKind::Cat(name));
            }
            Target::Move if button == BTN_LEFT => self.press_move(),
            Target::Emoji if button == BTN_LEFT => {
                self.feedback.tick();
                if self.pane_active.as_deref() == Some("emoji") {
                    // Already on the emoji pane: the key toggles back to
                    // letters, like ABC.
                    self.typing.set_symbols(false);
                    self.typing.clear_mods();
                } else {
                    // Landing is the grid top: recents, or the first
                    // category when they're still empty.
                    self.pane_name = "emoji".to_string();
                    self.emoji_scroll = 0.0;
                    let key = Key { code: 0, width: 1.0, kind: Kind::Pane("emoji".to_string()) };
                    let out = self.typing.key(&key, false, self.keymap.as_mut());
                    self.send(out);
                }
                self.sync_layout();
            }
            Target::Numpad if button == BTN_LEFT => {
                self.feedback.tick();
                if self.pane_lock {
                    // Off — on a field that itself wants the pad,
                    // `adaptive_off` does what `abc` does: letters until
                    // the field's kind changes.
                    self.pane_lock = false;
                    self.typing.set_symbols(false);
                    self.typing.clear_mods();
                    self.adaptive_off = self.adaptive_pane().is_some();
                } else {
                    // On — a manual lock that survives hides, reopens
                    // and field kinds: only this key (or `abc`) lets go.
                    self.pane_lock = true;
                    self.lock_pane = "numpad".to_string();
                    self.pane_name = "numpad".to_string();
                    self.adaptive_off = false;
                    let key = Key { code: 0, width: 1.0, kind: Kind::Pane("numpad".to_string()) };
                    let out = self.typing.key(&key, false, self.keymap.as_mut());
                    self.send(out);
                }
                self.sync_layout();
            }
            Target::Resize => {
                // On the dock the grip sizes the key area sideways and the
                // band's height; floating, the bottom-right corner resizes.
                // Free resize with a right-drag; a second tap inside the
                // window resets to the default size instead. On-screen
                // modifiers are for typing and don't change what it does.
                let double = button == BTN_LEFT
                    && self.resize_tap_at.is_some_and(|at| at.elapsed() < Duration::from_millis(self.config.caps_double_tap_ms));
                self.resize_tap_at = Some(Instant::now());
                if double {
                    self.pressed = None;
                    self.reset_size();
                } else {
                    self.drag = Some(if self.docked() && !self.locked() {
                        Drag::Dock {
                            start_local: self.pointer_pos,
                            start_size: (self.config.dock_width, self.config.height),
                            split: self.split_active(),
                        }
                    } else {
                        // The drag measures from the drawn surface — on
                        // an adaptive pane that's the pane size, not the
                        // base config's.
                        Drag::Resize {
                            start_local: self.pointer_pos,
                            start_size: self.size(),
                            start_w: self.config.width as f32,
                            free: button == BTN_RIGHT,
                        }
                    });
                }
            }
            Target::Hide if button == BTN_LEFT => {
                self.pressed = None;
                self.hide();
            }
            Target::Settings if button == BTN_LEFT => {
                self.pressed = None;
                self.open_settings();
            }
            Target::Clipboard if button == BTN_LEFT => {
                // A tap opens the recent-items picker on release; a hold
                // opens Klipper's own popup for editing when the timer
                // fires while still pressed.
                self.clipboard_held = false;
                self.clipboard_hold = self
                    .loop_handle
                    .insert_source(Timer::from_duration(LONG_PRESS), |_, _, app: &mut App| {
                        app.clipboard_hold = None;
                        if app.pressed == Some(Target::Clipboard) {
                            app.clipboard_held = true;
                            app.pressed = None;
                            app.dirty = true;
                            kde::open_clipboard_menu();
                        }
                        TimeoutAction::Drop
                    })
                    .ok();
            }
            _ => {}
        }
    }

    /// The gear: ask the compositor for an activation token off this press's
    /// serial, so the settings window — new or already open — comes to the
    /// front. If the compositor never answers, open without one.
    fn open_settings(&mut self) {
        if self.settings_token.is_some() {
            return;
        }
        let Some(activation) = &self.activation else {
            kde::open_settings(None);
            return;
        };
        let token = activation.get_activation_token(&self.qh, SettingsToken);
        if self.press_serial != 0
            && let Some(seat) = &self.seat
        {
            token.set_serial(self.press_serial, seat);
        }
        token.set_app_id("nebulakeys".to_string());
        if let Some(surface) = self.surface() {
            token.set_surface(&surface);
        }
        token.commit();
        self.settings_token = Some(token);
        let timer = Timer::from_duration(Duration::from_millis(500));
        self.loop_handle
            .insert_source(timer, |_, _, app: &mut App| {
                if let Some(token) = app.settings_token.take() {
                    token.destroy();
                    kde::open_settings(None);
                }
                TimeoutAction::Drop
            })
            .ok();
    }

    /// The move grip press: hold it (no slide past the deadzone) for the
    /// layout switcher — or slide to move (floating) / slide the centred
    /// key area along the dock (docked). The drag only begins once the
    /// deadzone is crossed, in `on_motion`.
    fn press_move(&mut self) {
        self.start_hold(0, 0, HoldKind::Layout);
    }

    /// The move grip's hold opens the layout switcher: floating, docked,
    /// docked-split — slide to a cell and release to apply.
    fn open_mode_menu(&mut self) {
        self.feedback.tick();
        self.mode_menu = Some(ModeMenu { selected: None });
        self.dirty = true;
    }

    /// The switcher's strip by the move grip: three cells, one per mode —
    /// above the grip floating (it's in the tail row), below it docked
    /// (it's in the top strip). Returns it and the cell width.
    fn mode_menu_rect(&self) -> Option<(Rect, f32)> {
        self.mode_menu.as_ref()?;
        let grip = self.hits.iter().find(|(_, t)| *t == Target::Move)?.0;
        let (w, _) = self.size();
        let cell = (grip.w * 1.4).max(38.0);
        let h = cell;
        let strip_w = cell * MODE_MENU.len() as f32;
        let x = (grip.x + grip.w / 2.0 - strip_w / 2.0).clamp(layout::PAD, w as f32 - strip_w - layout::PAD);
        // Above the grip unless that's off the surface — then below.
        let y = if grip.y - h - layout::PAD * 0.5 >= layout::PAD {
            grip.y - h - layout::PAD * 0.5
        } else {
            grip.y + grip.h + layout::PAD * 0.5
        };
        Some((Rect { x, y, w: strip_w, h }, cell))
    }

    /// `text` wrapped to `max_w` at `px`, at most `max_lines`. Words wrap
    /// whole where they fit; a word wider than a row breaks mid-word,
    /// like Klipper's popup (a URL is all one "word"). A cut-off last
    /// line ends with an ellipsis.
    fn wrap_lines(&mut self, text: &str, max_w: f32, px: f32, max_lines: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut line = String::new();
        let mut truncated = false;
        let push = |line: &mut String, lines: &mut Vec<String>| {
            lines.push(std::mem::take(line));
            lines.len() == max_lines
        };
        'outer: for word in text.split_whitespace() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if self.renderer.text_width(&candidate, px) <= max_w {
                line = candidate;
                continue;
            }
            if !line.is_empty() && push(&mut line, &mut lines) {
                truncated = true;
                break;
            }
            let mut rest = word;
            while self.renderer.text_width(rest, px) > max_w {
                // The longest prefix of `rest` that fits a fresh line —
                // always at least one char so the loop can't stall.
                let mut cut = 0;
                for (i, _) in rest.char_indices().skip(1) {
                    if self.renderer.text_width(&rest[..i], px) > max_w {
                        break;
                    }
                    cut = i;
                }
                let cut = if cut > 0 { cut } else { rest.char_indices().nth(1).map(|(i, _)| i).unwrap_or(rest.len()) };
                line.push_str(&rest[..cut]);
                if push(&mut line, &mut lines) {
                    truncated = true;
                    break 'outer;
                }
                rest = &rest[cut..];
            }
            line = rest.to_string();
        }
        if !line.is_empty() {
            if lines.len() < max_lines {
                lines.push(line);
            } else {
                truncated = true;
            }
        }
        if truncated && let Some(last) = lines.last_mut() {
            // Swap the last char for the ellipsis — the line keeps its width.
            last.pop();
            last.push('…');
        }
        lines
    }

    /// The clipboard picker: a column of recent copies below the strip's
    /// clipboard key (above it if that runs off the surface), each row
    /// wrapped to three lines. Returns the rect, a text line's height,
    /// and each row's `(lines, height)`.
    fn clip_menu_layout(&mut self) -> Option<ClipLayout> {
        let items = self.clip_menu.clone()?;
        let button = self.hits.iter().find(|(_, t)| *t == Target::Clipboard)?.0;
        let (sw, sh) = self.size();
        let f = self.draw_scale();
        let px = self.font_px(f) * CLIP_FONT;
        let line_h = px / f * 1.3;
        let w = (button.w * 9.0).clamp(220.0, (sw as f32 - 2.0 * layout::PAD).max(60.0));
        let mut rows = Vec::with_capacity(items.len());
        for text in &items {
            let lines = self.wrap_lines(text, (w - CLIP_PAD * 2.0) * f, px, 3);
            let rh = lines.len() as f32 * line_h + layout::PAD * 1.5;
            rows.push((lines, rh));
        }
        if items.is_empty() {
            // The empty state: one note row `clip_cell` never returns,
            // so it can't arm or paste.
            rows.push((vec!["Clipboard is empty".to_string()], line_h + layout::PAD * 1.5));
        }
        // A set box: about eight compact rows visible, the rest scrolls.
        // `content_h` counts the top inset so the box ends after the
        // last row's own padding.
        let content_h = layout::PAD * 0.75 + rows.iter().map(|(_, rh)| rh).sum::<f32>();
        let max_h = ((line_h + layout::PAD * 1.5) * 8.0).min((sh as f32 - layout::PAD * 4.0).max(60.0));
        let h = content_h.min(max_h);
        let max_scroll = (content_h - h).max(0.0);
        let x = (button.x + button.w / 2.0 - w / 2.0).clamp(layout::PAD, (sw as f32 - w - layout::PAD).max(layout::PAD));
        let y = if button.y + button.h + layout::PAD * 0.5 + h <= sh as f32 - layout::PAD {
            button.y + button.h + layout::PAD * 0.5
        } else {
            (button.y - h - layout::PAD * 0.5).max(layout::PAD)
        };
        Some((Rect { x, y, w, h }, line_h, max_scroll, rows))
    }

    /// The picker row under `pos`, like `mode_cell`.
    fn clip_cell(&mut self, pos: (f64, f64)) -> Option<usize> {
        let count = self.clip_menu.as_ref()?.len();
        if count == 0 {
            // The "Clipboard is empty" note isn't a paste target.
            return None;
        }
        let (rect, _, _, rows) = self.clip_menu_layout()?;
        if !rect.contains(pos.0 as f32, pos.1 as f32) {
            return None;
        }
        // Rows start a little below the box's top and shift with scroll.
        let mut y = rect.y + layout::PAD * 0.75 - self.clip_scroll;
        if (pos.1 as f32) < y {
            return None;
        }
        for (i, (_, rh)) in rows.iter().enumerate() {
            if (pos.1 as f32) >= y && (pos.1 as f32) < y + rh {
                return Some(i.min(count - 1));
            }
            y += rh;
        }
        Some(count - 1)
    }

    /// The switcher cell under `pos`, like `popup_cell`.
    fn mode_cell(&self, pos: (f64, f64)) -> Option<usize> {
        self.mode_menu.as_ref()?;
        let (rect, cell) = self.mode_menu_rect()?;
        let (px, py) = (pos.0 as f32, pos.1 as f32);
        if py < rect.y - rect.h * 0.6 || py > rect.y + rect.h || px < rect.x - cell * 0.5 || px > rect.x + rect.w + cell * 0.5 {
            return None;
        }
        Some(((px - rect.x) / cell).clamp(0.0, MODE_MENU.len() as f32 - 1.0) as usize)
    }

    /// A board key's rect by its modifier label — the Super/Alt cards
    /// point there (those keys live in the rows, not the strip).
    fn modifier_hit(&self, name: &str) -> Option<Rect> {
        self.hits.iter().find_map(|&(r, t)| match t {
            Target::Key(row, i) if matches!(&self.rows[row][i].kind, Kind::Modifier(n) if *n == name) => Some(r),
            _ => None,
        })
    }

    /// The rect a tour card rings — `None` floats the card (the step
    /// has no anchor, or its anchor isn't on this board).
    fn tutorial_anchor(&self, step: &TutorialStep) -> Option<Rect> {
        match step.anchor {
            TutorialAnchor::Float => None,
            TutorialAnchor::Target(target) => self.hits.iter().find(|&(_, t)| *t == target).map(|&(r, _)| r),
            TutorialAnchor::Modifier(name) => self.modifier_hit(name),
            TutorialAnchor::Altcodes if self.config.altcodes => self.modifier_hit("Alt"),
            TutorialAnchor::Altcodes => None,
            TutorialAnchor::LoginScreen => None,
        }
    }

    /// Skip steps whose anchor isn't on the board (altcodes off, a
    /// pinned pane without modifiers) — running past the end is the
    /// tour finished.
    fn tutorial_skip_missing(&mut self) {
        while let Some(step) = self.tutorial {
            match TUTORIAL.get(step) {
                None => self.tutorial = None,
                Some(s) if matches!(s.anchor, TutorialAnchor::Float) => break,
                Some(s) if matches!(s.anchor, TutorialAnchor::LoginScreen) => {
                    // Only when the greeter could run us and isn't.
                    if crate::login::status() == crate::login::Status::Disabled { break } else { self.tutorial = Some(step + 1) }
                }
                Some(s) if self.tutorial_anchor(s).is_some() => break,
                Some(_) => self.tutorial = Some(step + 1),
            }
        }
    }

    /// Step 0, skipping cards with no anchor on this board. No other
    /// overlay shares the screen with a tour.
    fn start_tutorial(&mut self) {
        self.clip_menu = None;
        self.mode_menu = None;
        self.popup = None;
        self.tutorial = Some(0);
        self.tutorial_press = None;
        self.tutorial_skip_missing();
        if self.tutorial.is_none() {
            self.tutorial_finish();
        }
        self.dirty = true;
    }

    /// Next on release commits a card; running out of steps ends it.
    fn tutorial_next(&mut self) {
        let Some(step) = self.tutorial else { return };
        self.tutorial = Some(step + 1);
        self.tutorial_skip_missing();
        if self.tutorial.is_none() {
            self.tutorial_finish();
        }
    }

    /// The tour ends — ran out, skipped, or dismissed — and won't start
    /// itself again: the `tutorial-seen` marker goes down. Replay lives
    /// on the settings page.
    fn tutorial_finish(&mut self) {
        self.tutorial = None;
        self.tutorial_press = None;
        if !self.tutorial_seen {
            self.tutorial_seen = true;
            if !crate::config::greeter() {
                let _ = crate::config::write_atomic(&crate::config::data_dir().join("tutorial-seen"), "");
            }
        }
        self.dirty = true;
    }

    /// The tour's login-screen card: enable it through the privileged
    /// helper — pkexec asks for the password itself.
    fn login_screen_enable(&self) {
        for helper in ["/usr/libexec/nebulakeys-login-screen", "/usr/local/libexec/nebulakeys-login-screen"] {
            if std::path::Path::new(helper).exists() {
                let _ = std::process::Command::new("pkexec").arg(helper).arg("on").spawn();
                return;
            }
        }
    }

    /// Which of the card's buttons a point is on.
    fn tutorial_button(&mut self, pos: (f64, f64)) -> Option<TutorialBtn> {
        let t = self.tutorial_layout()?;
        let (px, py) = (pos.0 as f32, pos.1 as f32);
        if t.skip.contains(px, py) {
            return Some(TutorialBtn::Skip);
        }
        t.next.contains(px, py).then_some(TutorialBtn::Next)
    }

    /// The tour card's geometry and wrapped text for the current step.
    fn tutorial_layout(&mut self) -> Option<TutorialLayout> {
        let step = TUTORIAL.get(self.tutorial?)?;
        let anchor = self.tutorial_anchor(step);
        let (sw, sh) = self.size();
        let (sw, sh) = (sw as f32, sh as f32);
        let f = self.draw_scale();
        let font_px = self.font_px(f);
        let w = (sw * 0.55).clamp(200.0, (sw - layout::PAD * 2.0).max(60.0));
        let inner = w - TOUR_PAD * 2.0;
        let body = self.wrap_lines(step.body, inner * f, font_px * TOUR_BODY, 6);
        let title_lh = font_px * TOUR_TITLE / f * 1.3;
        let body_lh = font_px * TOUR_BODY / f * 1.35;
        let btn_h = font_px / f * 1.6;
        let h = TOUR_PAD + title_lh + TOUR_PAD * 0.4 + body.len() as f32 * body_lh + TOUR_PAD * 0.7 + btn_h + TOUR_PAD;
        // Below an anchor in the top half (the strip), above a low one
        // (the modifier row); centred when nothing's ringed.
        let below = anchor.is_none_or(|a| a.y + a.h / 2.0 < sh / 2.0);
        let gap = layout::PAD;
        let (x, y) = match anchor {
            Some(a) => {
                let x = (a.x + a.w / 2.0 - w / 2.0).clamp(layout::PAD, (sw - w - layout::PAD).max(layout::PAD));
                let y = if below { (a.y + a.h + gap).min(sh - h - layout::PAD) } else { (a.y - h - gap).max(layout::PAD) };
                (x, y)
            }
            None => ((sw - w) / 2.0, sh * 0.32),
        };
        let btn_w = (inner - TOUR_PAD) / 2.0;
        let btn_y = y + h - TOUR_PAD - btn_h;
        Some(TutorialLayout {
            card: Rect { x, y, w, h },
            anchor,
            below,
            body,
            title_y: y + TOUR_PAD + title_lh / 2.0,
            body_y: y + TOUR_PAD + title_lh + TOUR_PAD * 0.4 + body_lh / 2.0,
            body_lh,
            skip: Rect { x: x + TOUR_PAD, y: btn_y, w: btn_w, h: btn_h },
            next: Rect { x: x + w - TOUR_PAD - btn_w, y: btn_y, w: btn_w, h: btn_h },
        })
    }

    /// The switcher's pick: `mode` `floating`|`docked`, `split` the thumb
    /// clusters — a no-op on the mode already up.
    fn apply_layout(&mut self, mode: &str, split: bool) {
        if (mode, split) == (self.config.mode.as_str(), self.config.split) || self.locked() || self.input_panel.is_none() {
            return;
        }
        self.config.mode = mode.to_string();
        self.config.split = split;
        self.config_dirty = true;
        if !self.shown() {
            return;
        }
        if self.dock.is_some() != self.docked() {
            self.hide();
            self.show();
        } else {
            // A split flip on the dock is a relayout; on the floating
            // split the surface also reshapes — output-wide and pinned
            // to the bottom edge, or back to the floating box.
            if let Some(layer) = &self.layer {
                let (w, h) = self.size();
                layer.set_size(w, h);
                if self.floating_split() {
                    layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT);
                    layer.set_margin(0, 0, 0, 0);
                } else {
                    layer.set_anchor(Anchor::TOP | Anchor::LEFT);
                    layer.set_margin(self.config.y, 0, 0, self.config.x);
                }
                layer.commit();
            }
            self.layout_hits();
            self.dirty = true;
        }
    }

    fn start_move(&mut self) {
        self.stop_repeat();
        // A finger sends no relative motion, even if the mouse moved a moment ago.
        self.drag = Some(if self.finger.is_none() && self.pointer_is_mouse() {
            Drag::Move { offset: (0.0, 0.0), start_margin: (self.config.x, self.config.y) }
        } else {
            Drag::MoveAbsolute { grab: self.pointer_pos }
        });
    }

    fn on_release(&mut self) {
        // An actual release or handoff commits this finger's action.
        self.touch_cycle = None;
        self.press_typed = None;
        // A release on the tour card's armed button commits it; any
        // other release just disarms — the press stays swallowed.
        if self.tutorial.is_some() {
            if let Some(btn) = self.tutorial_press.take()
                && self.tutorial_button(self.pointer_pos) == Some(btn)
            {
                match btn {
                    TutorialBtn::Skip => self.tutorial_finish(),
                    TutorialBtn::Next => {
                        if let Some(step) = self.tutorial
                            && matches!(TUTORIAL[step].anchor, TutorialAnchor::LoginScreen)
                        {
                            self.login_screen_enable();
                        }
                        self.tutorial_next();
                    }
                }
            }
            self.dirty = true;
            return;
        }
        // Let go before the long press fired: a modifier's tap; a held
        // spacebar's tap (it types on release); a character whose output
        // was held back for a popup that never opened — the tap commits it.
        // Off the key, though, a release is an escape: nothing commits.
        if let Some(hold) = self.hold.take() {
            self.loop_handle.remove(hold.token);
            let on_key = self.on_held_key(hold.row, hold.index);
            match hold.kind {
                // A rail tap jumps the grid to its section — still on the
                // icon it started on, that is.
                HoldKind::Cat(name) => {
                    if self.hit(self.pointer_pos) == Some(Target::EmojiCat(name)) {
                        self.emoji_scroll = self.cat_start(name).min(self.emoji_max_scroll());
                        self.dirty = true;
                    }
                }
                HoldKind::Popup(pending) | HoldKind::Emoji(pending) if on_key => self.send_quiet(pending.outputs),
                // The move grip's hold opened the switcher — its tap does
                // nothing (it isn't `rows[0][0]`'s key).
                HoldKind::Layout => {}
                _ if on_key => {
                    self.perform_key(hold.row, hold.index, false);
                }
                _ => {}
            }
        }
        // The layout switcher stays up past the hold's own release — a
        // later tap arms a cell on press and applies it here on release.
        if let Some(i) = self.mode_menu.as_ref().and_then(|m| m.selected) {
            self.mode_menu = None;
            let (mode, split, _) = MODE_MENU[i];
            self.apply_layout(mode, split);
        }
        // A pick goes out instead of the held-back press; back on the key
        // commits the press as a tap; off both is an escape — nothing.
        if self.popup.is_some() {
            let cell = self.popup_cell(self.pointer_pos);
            let on_key = self.popup.as_ref().is_some_and(|p| self.on_held_key(p.row, p.index));
            let popup = self.popup.take().unwrap();
            let pick = cell.and_then(|i| popup.items.get(i));
            dlog(format!("release: popup typed={:?} pick={:?} on_key={on_key}", popup.pending.typed, pick.map(|item| &item.label)));
            match pick {
                // A nav pick emits its key code; a text pick types.
                Some(item) if item.code.is_some() => {
                    self.send_quiet(vec![Output::Key { code: item.code.unwrap(), held: vec![] }]);
                }
                Some(item) => {
                    let out = self.typing.pick_alternate(&popup.pending.typed, &item.label);
                    self.send_quiet(out);
                }
                None if on_key => self.send_quiet(popup.pending.outputs),
                None => {}
            }
        }
        // The picker's armed row pastes if the release is still on it —
        // a scroll-drag already cleared `clip_down`, so it types nothing.
        if let Some(i) = self.clip_down.take()
            && self.clip_cell(self.pointer_pos) == Some(i)
            && let Some(text) = self.clip_menu.as_ref().and_then(|items| items.get(i)).cloned()
        {
            self.send(vec![Output::Text(text)]);
            self.clip_menu = None;
        }
        self.cursor_slide = None;
        self.backspace_slide = None;
        self.stop_repeat();
        if let Some(drag) = self.drag.take() {
            // Only position/size drags write the config back; an emoji
            // scroll changes nothing about where the surface sits.
            self.config_dirty = matches!(
                drag,
                Drag::Move { .. } | Drag::MoveAbsolute { .. } | Drag::Resize { .. } | Drag::Dock { .. } | Drag::DockMove { .. }
            );
        }
        // The clipboard key's tap: the hold already opened Klipper — a
        // release still on the key fetches the recent-items picker.
        if self.pressed == Some(Target::Clipboard) {
            if let Some(token) = self.clipboard_hold.take() {
                self.loop_handle.remove(token);
            }
            if !self.clipboard_held && self.hit(self.pointer_pos) == Some(Target::Clipboard) {
                kde::fetch_clipboard_items(self.tx.clone());
            }
            self.clipboard_held = false;
        }
        self.pressed = None;
        self.dirty = true;
    }

    /// The mouse went away mid-press (unplugged, or a suspend): no release
    /// will come, so stop Backspace repeating and drop a pending long press
    /// without the click a release would make. A finger's press is left alone.
    fn pointer_cancel(&mut self) {
        if self.finger.is_some() {
            return;
        }
        if let Some(hold) = self.hold.take() {
            self.loop_handle.remove(hold.token);
        }
        self.popup = None;
        self.mode_menu = None;
        self.clip_menu = None;
        self.clip_down = None;
        self.cursor_slide = None;
        self.backspace_slide = None;
        self.stop_repeat();
        if let Some(drag) = self.drag.take() {
            // Only position/size drags write the config back; an emoji
            // scroll changes nothing about where the surface sits.
            self.config_dirty = matches!(
                drag,
                Drag::Move { .. } | Drag::MoveAbsolute { .. } | Drag::Resize { .. } | Drag::Dock { .. } | Drag::DockMove { .. }
            );
        }
        self.pressed = None;
        self.hover = None;
        self.dirty = true;
    }

    /// Another finger landed on a key: typing with two thumbs, the next one
    /// often lands before the last one lifts. End the last press as if it had
    /// lifted. But a modifier stays on until its finger really lifts, as on
    /// other keyboards.
    fn next_finger(&mut self) {
        let Some(finger) = self.finger.take() else { return };
        let mut held = None;
        if let Some(Target::Key(r, i)) = self.pressed
            && let Key { code, kind: Kind::Modifier(_), .. } = &self.rows[r][i]
        {
            let code = *code;
            let mods = self.typing.mods();
            // A quick chord also takes over an existing one-shot. Keep
            // deliberate locks and a long press that turned a lock off.
            let turns_on = !mods.is_locked(code) && (self.hold.is_some() || mods.is_active(code));
            self.stop_repeat();
            if turns_on {
                self.typing.hold_modifier(code);
                held = Some(code);
            }
        }
        self.other_fingers.push((finger, held));
        self.on_release();
    }

    /// End an earlier contact, or all of them on cancellation.
    fn release_other_fingers(&mut self, finger: Option<i32>) {
        self.other_fingers.retain(|&(id, code)| {
            if finger.is_some_and(|finger| finger != id) {
                return true;
            }
            if let Some(code) = code {
                self.typing.release_modifier(code);
                self.dirty = true;
                // A held Ctrl+C must not turn into a stream of plain c's.
                if let Some((token, _)) = self.repeat.take() {
                    self.loop_handle.remove(token);
                }
            }
            false
        });
    }

    /// End a finger's press without the click a release would make.
    fn touch_cancel(&mut self) {
        if let Some((code, prior)) = self.touch_cycle.take() {
            self.typing.cancel_long_press(code, prior);
            self.dirty = true;
        }
        self.release_other_fingers(None);
        if self.finger.take().is_none() {
            return;
        }
        if let Some(hold) = self.hold.take() {
            self.loop_handle.remove(hold.token);
        }
        self.popup = None;
        self.mode_menu = None;
        self.clip_menu = None;
        self.clip_down = None;
        self.cursor_slide = None;
        self.backspace_slide = None;
        self.stop_repeat();
        if let Some(drag) = self.drag.take() {
            // Only position/size drags write the config back; an emoji
            // scroll changes nothing about where the surface sits.
            self.config_dirty = matches!(
                drag,
                Drag::Move { .. } | Drag::MoveAbsolute { .. } | Drag::Resize { .. } | Drag::Dock { .. } | Drag::DockMove { .. }
            );
        }
        self.pressed = None;
        self.dirty = true;
    }

    fn on_motion(&mut self) {
        // The tour swallows drags — nothing slides under it.
        if self.tutorial.is_some() {
            return;
        }
        // The move grip's deadzone: crossing it cancels the switcher hold
        // and starts the drag — moving the surface floating, sliding the
        // centred key area along the dock (nothing to slide when it's
        // full-width or split).
        if self.drag.is_none()
            && matches!(self.pressed, Some(Target::Move))
            && (self.pointer_pos.0 - self.press_at.0).hypot(self.pointer_pos.1 - self.press_at.1) > self.config.swipe_deadzone as f64
        {
            if let Some(hold) = self.hold.take() {
                self.loop_handle.remove(hold.token);
            }
            if self.docked() {
                if !self.config.split && self.config.dock_layout != "full" {
                    self.drag = Some(Drag::DockMove { start_local: self.pointer_pos, start_x: self.config.dock_x });
                }
            } else if !self.floating_split() {
                // The floating split is pinned to the output's edges —
                // nothing to slide; hold still opens the switcher.
                self.start_move();
            }
        }
        if let Some(&Drag::DockMove { start_local, start_x }) = self.drag.as_ref() {
            // The offset counts from centre in both directions.
            let (w, _) = self.size();
            let kw = (self.config.dock_width as f32).clamp(MIN_W as f32, (w as f32 - 2.0 * layout::PAD).max(MIN_W as f32));
            let room = ((w as f32 - kw) / 2.0 - layout::PAD).max(0.0) as i32;
            let x = start_x + (self.pointer_pos.0 - start_local.0) as i32;
            let x = x.clamp(-room, room);
            if x != self.config.dock_x {
                self.config.dock_x = x;
                self.layout_hits();
                self.config_dirty = true;
                self.dirty = true;
            }
            return;
        }
        if let Some(&Drag::Dock { start_local, start_size, split }) = self.drag.as_ref() {
            let dx = (self.pointer_pos.0 - start_local.0) as f32;
            let dy = (self.pointer_pos.1 - start_local.1) as f32;
            let (ow, oh) = self.output_size().unwrap_or((MAX_SIDE as i32, MAX_SIDE as i32));
            if split {
                // The grip is the right cluster's inner edge: toward the
                // middle grows the clusters — `dock_width`, the key scale
                // the whole dock shares. The middle gap is what's left.
                self.config.dock_width =
                    (start_size.0 as f32 - dx).round().clamp(MIN_W as f32, (ow as f32 - layout::KEY_GAP).max(MIN_W as f32)) as u32;
            } else if self.config.dock_layout != "full" {
                // Centred: a pixel sideways grows the key area on both sides.
                self.config.dock_width =
                    (start_size.0 as f32 + 2.0 * dx).round().clamp(MIN_W as f32, (ow as f32 - 2.0 * layout::PAD).max(MIN_W as f32)) as u32;
            }
            self.config.height = (start_size.1 as f32 - dy).round().clamp(MIN_H as f32, (oh as f32 * 0.75).max(MIN_H as f32)) as u32;
            self.layout_hits();
            self.config_dirty = true;
            self.dirty = true;
            return;
        }
        if let Some(&Drag::Resize { start_local, start_size, start_w, free }) = self.drag.as_ref() {
            let target = (
                start_size.0 as f32 + (self.pointer_pos.0 - start_local.0) as f32,
                start_size.1 as f32 + (self.pointer_pos.1 - start_local.1) as f32,
            );
            self.resize_to(target, free, start_size, start_w);
            return;
        }
        if let Some(&Drag::MoveAbsolute { grab }) = self.drag.as_ref() {
            // Positions are relative to where the surface was when KWin sent them,
            // so only trust them once the last margin change is confirmed.
            if !self.move_sync_pending {
                let x = self.config.x + (self.pointer_pos.0 - grab.0).round() as i32;
                let y = self.config.y + (self.pointer_pos.1 - grab.1).round() as i32;
                if self.set_position(x, y) {
                    self.conn.display().sync(&self.qh, MoveSync);
                    self.move_sync_pending = true;
                }
            }
            return;
        }
        // A vertical drag inside the clipboard picker scrolls it — the
        // armed row's paste is cancelled, so nothing fires when the
        // finger lifts.
        if self.drag.is_none()
            && self.clip_down.is_some()
            && (self.pointer_pos.1 - self.press_at.1).abs() > self.config.swipe_deadzone as f64
        {
            self.clip_down = None;
            self.drag = Some(Drag::Clip { last_y: self.pointer_pos.1 });
        }
        if matches!(self.drag, Some(Drag::Clip { .. })) {
            let max = self.clip_menu_layout().map(|(_, _, m, _)| m).unwrap_or(0.0);
            let Some(Drag::Clip { last_y }) = self.drag.as_mut() else { return };
            self.clip_scroll = (self.clip_scroll + (*last_y - self.pointer_pos.1) as f32).clamp(0.0, max);
            *last_y = self.pointer_pos.1;
            self.dirty = true;
            return;
        }
        // On the emoji pane a vertical drag from the window scrolls the
        // grid — the held cell's press is cancelled, so nothing fires when
        // the finger lifts where a different emoji now sits.
        if self.drag.is_none()
            && matches!(self.pressed, Some(Target::EmojiCell(..)))
            && (self.pointer_pos.1 - self.press_at.1).abs() > self.config.swipe_deadzone as f64
        {
            if let Some(hold) = self.hold.take() {
                self.loop_handle.remove(hold.token);
            }
            self.pressed = None;
            self.drag = Some(Drag::Emoji { last_y: self.pointer_pos.1 });
        }
        if matches!(self.drag, Some(Drag::Emoji { .. })) {
            let unit_h = self.emoji_unit_h();
            let max = self.emoji_max_scroll();
            let Some(Drag::Emoji { last_y }) = self.drag.as_mut() else { return };
            self.emoji_scroll = (self.emoji_scroll + (*last_y - self.pointer_pos.1) / unit_h).clamp(0.0, max);
            *last_y = self.pointer_pos.1;
            self.dirty = true;
            return;
        }
        // A vertical drag off a rail icon scrolls the rail — the icon's
        // held jump is cancelled, so nothing fires on release.
        if self.drag.is_none()
            && matches!(self.pressed, Some(Target::EmojiCat(..)))
            && (self.pointer_pos.1 - self.press_at.1).abs() > self.config.swipe_deadzone as f64
        {
            if let Some(hold) = self.hold.take() {
                self.loop_handle.remove(hold.token);
            }
            self.pressed = None;
            self.drag = Some(Drag::Rail { last_y: self.pointer_pos.1 });
        }
        if matches!(self.drag, Some(Drag::Rail { .. })) {
            let cell = self.rail_cell_px();
            let max = self.rail_max_scroll();
            let Some(Drag::Rail { last_y }) = self.drag.as_mut() else { return };
            self.rail_scroll = (self.rail_scroll + (*last_y - self.pointer_pos.1) / cell).clamp(0.0, max);
            *last_y = self.pointer_pos.1;
            self.dirty = true;
            return;
        }
        // The alternates popup tracks the pointer across its cells; off
        // the strip clears the pick, so releasing back on the key is an
        // escape back to the letter.
        if self.popup.is_some() {
            let cell = self.popup_cell(self.pointer_pos);
            if let Some(popup) = self.popup.as_mut()
                && popup.selected != cell
            {
                popup.selected = cell;
                self.dirty = true;
            }
            return;
        }
        // A held spacebar slides the text cursor: an arrow per `step` pixels,
        // scaled by acceleration — but not until the deadzone is crossed.
        if self.cursor_slide.is_some() {
            let mut arrows = Vec::new();
            if let Some(slide) = self.cursor_slide.as_mut() {
                let deadzone = self.config.swipe_deadzone as f64;
                if !slide.armed {
                    // Re-anchor at the crossing instead of emitting the
                    // arrows the deadzone held back.
                    if (self.pointer_pos.0 - slide.anchor).abs() >= deadzone {
                        slide.anchor = self.pointer_pos.0;
                        slide.armed = true;
                    }
                } else {
                    let total = self.pointer_pos.0 - slide.anchor;
                    let scaled = total * (1.0 + slide.accel * total.abs() / slide.step);
                    let steps = (scaled / slide.step).trunc() as i32;
                    if steps != slide.emitted {
                        let code = if steps > slide.emitted { 106 } else { 105 };
                        arrows = (0..(steps - slide.emitted).unsigned_abs()).map(|_| Output::Key { code, held: Vec::new() }).collect();
                        slide.emitted = steps;
                    }
                }
            }
            self.send(arrows);
            return;
        }
        // Backspace swipe: each `step` left of the deadzone deletes a word.
        if let Some((mut next_x, step)) = self.backspace_slide {
            let mut out = Vec::new();
            while next_x - self.pointer_pos.0 > 0.0 {
                out.extend(self.typing.word_delete());
                next_x -= step;
            }
            self.backspace_slide = Some((next_x, step));
            if !out.is_empty() {
                // Swiping replaces holding the key down.
                self.stop_repeat();
                self.send(out);
            }
            return;
        }
        // No hover while pressing: a finger is only there while pressing,
        // and a mouse drag lighting up keys it slides over is misleading.
        if self.drag.is_some() || self.finger.is_some() || self.pressed.is_some() {
            return;
        }
        let hover = self.hit(self.pointer_pos);
        if hover != self.hover {
            self.hover = hover;
            self.set_cursor(hover);
            self.dirty = true;
        }
    }

    fn on_relative_motion(&mut self, delta: (f64, f64)) {
        self.last_relative = Some(Instant::now());
        let Some(Drag::Move { offset, start_margin }) = self.drag.as_mut() else { return };
        offset.0 += delta.0;
        offset.1 += delta.1;
        let x = start_margin.0 + offset.0.round() as i32;
        let y = start_margin.1 + offset.1.round() as i32;
        self.set_position(x, y);
    }

    /// A recent relative motion means the pointer is a mouse.
    fn pointer_is_mouse(&self) -> bool {
        self.last_relative.is_some_and(|t| t.elapsed() < Duration::from_millis(500))
    }

    /// A double tap on the resize grip: back to the default size — the
    /// floating box, or the docked band's key area, height, and gap.
    fn reset_size(&mut self) {
        let d = Config::default();
        if self.docked() && !self.locked() {
            (self.config.dock_width, self.config.height) = (d.dock_width, d.height);
            if self.split_active() {
                self.config.split_gap = d.split_gap;
            }
            self.region_area = None;
        } else {
            (self.config.width, self.config.height) = (d.width, d.height);
            if self.config.split {
                self.config.split_gap = d.split_gap;
            }
            if self.adaptive_size.is_some() {
                // On a pane the surface is the adaptive size — re-derive
                // it from the reset config rather than sizing to base.
                self.apply_adaptive_size();
            } else if let Some(layer) = &self.layer {
                let (w, h) = self.size();
                layer.set_size(w, h);
                layer.commit();
            }
        }
        self.layout_hits();
        self.config_dirty = true;
        self.dirty = true;
    }

    /// During a resize drag: ask for the size that puts the bottom-right
    /// corner at `target` (width, height), kept on the output.
    fn resize_to(&mut self, target: (f32, f32), free: bool, start_size: (u32, u32), start_w: f32) {
        let (ow, oh) = self.output_size().unwrap_or((MAX_SIDE as i32, MAX_SIDE as i32));
        let room = |output: i32, at: i32| (output - at).min(MAX_SIDE as i32) as f32;
        let max = (room(ow, self.config.x), room(oh, self.config.y));
        if self.floating_split() {
            // The band is bottom-anchored and output-wide: the grip is
            // the right cluster's inner edge — toward the middle grows
            // the clusters (`config.width`, the scale the whole board
            // shares), the gap is what's left; up/down moves the top
            // edge, hard-capped at the screen's top.
            self.config.width = (start_w - (target.0 - start_size.0 as f32))
                .clamp(MIN_W as f32, (ow as f32 - layout::KEY_GAP).max(MIN_W as f32))
                .round() as u32;
            // Pointer coords are surface-local and the band grows from the
            // top edge: a realized growth shifts every local y down by the
            // same amount. Compensating with the current height keeps the
            // delta in output space — `2·start − target` would read the
            // surface's own move as drag and oscillate.
            self.config.height = (self.size().1 as f32 + start_size.1 as f32 - target.1).clamp(MIN_H as f32, oh as f32).round() as u32;
            if let Some(layer) = &self.layer {
                let (w, h) = self.size();
                layer.set_size(w, h);
                layer.commit();
            }
            self.layout_hits();
            self.config_dirty = true;
            return;
        }
        // MIN_W/MIN_H are for the fifteen-unit board — on a narrow pane
        // they sit above its adaptive size, so scale the bounds into the
        // pane's surface space along the config axis each derives from.
        let min = if let Some((aw, ah)) = self.adaptive_size {
            let scale = |m: u32, a: u32, b: u32| {
                (m as f32 - 2.0 * layout::PAD) * (a as f32 - 2.0 * layout::PAD) / (b as f32 - 2.0 * layout::PAD).max(1.0)
                    + 2.0 * layout::PAD
            };
            (scale(MIN_W, aw, self.config.width), scale(MIN_H, ah, self.config.height))
        } else {
            (MIN_W as f32, MIN_H as f32)
        };
        if let Some((aw, ah)) = self.adaptive_size {
            // The pane's surface is its adaptive size, each axis derived
            // from its config axis — so a drag scales each independently:
            // the pad tracks the finger either direction (a pane has no
            // aspect band — `layout::resize`'s is the letter layout's),
            // and letters keep the new shape on return.
            let w = target.0.clamp(min.0, max.0);
            let h = target.1.clamp(min.1, max.1);
            let grow = |base: u32, want: f32, have: f32, lo: u32, hi: f32| {
                let ratio = (want - 2.0 * layout::PAD).max(1.0) / (have - 2.0 * layout::PAD).max(1.0);
                ((base as f32 - 2.0 * layout::PAD).max(0.0) * ratio + 2.0 * layout::PAD).clamp(lo as f32, hi).round() as u32
            };
            self.config.width = grow(self.config.width, w, aw as f32, MIN_W, max.0);
            self.config.height = grow(self.config.height, h, ah as f32, MIN_H, max.1);
            self.apply_adaptive_size();
            self.config_dirty = true;
            return;
        }
        // Split is a docked shape — a floating drag resizes whole rows.
        let (w, h) = layout::resize(target, free, self.config.function_row, false, min, max);
        if (w, h) == (self.config.width, self.config.height) {
            return;
        }
        if let Some(layer) = &self.layer {
            layer.set_size(w, h);
            layer.commit();
        } else if self.dock.is_some() {
            // No configure comes on an input panel — its size is the
            // buffer's, so set it directly and redraw. `w` is the centred
            // key area's width here; the surface stays output-wide.
            (self.config.dock_width, self.config.height) = (w.min(ow.max(0) as u32), h);
            self.layout_hits();
            self.config_dirty = true;
            self.dirty = true;
        }
    }

    // Moving the surface changes where a stationary mouse is on it. This
    // happens both when fitting a smaller screen and when dragging, e.g.
    // with a finger. The next button event brings no coordinates.
    fn record_position(&mut self, x: i32, y: i32) {
        self.mouse_pos.0 -= f64::from(x) - f64::from(self.config.x);
        self.mouse_pos.1 -= f64::from(y) - f64::from(self.config.y);
        self.hover = None;
        (self.config.x, self.config.y) = (x, y);
    }

    /// Moves the panel (clamped to the output); returns whether it moved.
    fn set_position(&mut self, mut x: i32, mut y: i32) -> bool {
        // A pane's surface is its adaptive size, not the board's — the
        // pad must be able to reach the output's right edge.
        if let Some((ow, oh)) = self.output_size() {
            let (sw, sh) = self.size();
            x = x.clamp(0, (ow - sw as i32).max(0));
            y = y.clamp(0, (oh - sh as i32).max(0));
        }
        if (x, y) == (self.config.x, self.config.y) {
            return false;
        }
        self.record_position(x, y);
        if let Some(layer) = &self.layer {
            layer.set_margin(y, 0, 0, x);
            layer.commit();
        }
        true
    }
}

// ---------------------------------------------------------------- Wayland handlers

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, factor: i32) {
        if factor != self.scale {
            self.scale = factor;
            self.pool = None;
            self.dirty = true;
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, output: &wl_output::WlOutput) {
        if self.surface().is_some_and(|s| s == *surface) {
            self.panel_output = Some(output.clone());
            self.fit_to_output();
        }
    }
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, output: &wl_output::WlOutput) {
        if self.panel_output.as_ref() == Some(output) {
            self.panel_output = None;
        }
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if self.locked() && self.lock_panel.is_none() {
            self.create_lock_panel(output);
            return;
        }
        self.fit_to_output();
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.fit_to_output();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if self.panel_output.as_ref() == Some(&output) {
            self.panel_output = None;
        }
        // The docked panel's output went away (a dock unplugged): re-dock
        // on an output that's left, like the lock panel does.
        if !self.locked() && self.dock.is_some() && self.panel_output.is_none() {
            if let Some((surface, _)) = self.dock.take() {
                surface.destroy();
            }
            self.region_split = false;
            self.region_overlay = false;
            self.region_area = None;
            if let Some(other) = self.output_state.outputs().next() {
                self.create_dock_panel(other);
            }
        }
        // The lock-screen panel's output went away (a dock unplugged while
        // locked): make it again on an output that's left.
        if self.locked() && self.lock_output.as_ref() == Some(&output) {
            self.drop_lock_panel();
            if let Some(other) = self.output_state.outputs().find(|o| *o != output) {
                self.create_lock_panel(other);
            }
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.touch_cancel();
        self.drop_fractional();
        self.layer = None;
        self.panel_output = None;
        self.drag = None;
        self.pressed = None;
        self.hover = None;
        self.stop_repeat();
        self.pool = None;
        self.configured = false;
        self.frame_pending = false;
        self.update_tray();
        self.schedule_reshow();
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        // An adaptive-resize echo is the pane's size, not the user's —
        // writing it would shrink the size we restore on leaving.
        if self.adaptive_size.is_none() {
            // The split's echo is the output's width, not a size to save.
            if configure.new_size.0 > 0 && !self.docked() && !self.split_active() {
                self.config.width = configure.new_size.0;
            }
            if configure.new_size.1 > 0 {
                self.config.height = configure.new_size.1;
            }
        }
        if !self.configured {
            self.schedule_offscreen_check();
        }
        self.configured = true;
        self.frame_pending = false;
        self.dirty = true;
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        self.seat.get_or_insert(seat.clone());
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            // Only used to receive the system keymap; this surface never takes focus.
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer
            && self.pointer.is_none()
            && let Ok(pointer) = self.seat_state.get_pointer(qh, &seat)
        {
            self.cursor_device = self.cursor_shapes.as_ref().map(|m| m.get_shape_device(&pointer, qh));
            self.relative_pointer = self.relative_state.get_relative_pointer(&pointer, qh).ok();
            self.pointer = Some(pointer);
        }
        if capability == Capability::Touch && self.touch.is_none() {
            self.touch = self.seat_state.get_touch(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard
            && let Some(kb) = self.keyboard.take()
        {
            kb.release();
        }
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
            // Dropping a proxy doesn't destroy it: without these, KWin keeps
            // sending to the old objects, and after a suspend or VT switch
            // every relative motion arrives once more (the panel outruns the
            // cursor when dragged).
            if let Some(device) = self.cursor_device.take() {
                device.destroy();
            }
            if let Some(relative) = self.relative_pointer.take() {
                relative.destroy();
            }
            self.pointer_cancel();
        }
        if capability == Capability::Touch {
            if let Some(touch) = self.touch.take() {
                touch.release();
            }
            self.touch_cancel();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
    }
    fn update_keymap(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, keymap: Keymap<'_>) {
        match SystemKeymap::from_string(keymap.as_string(), layout::common_codes()) {
            Some(mut km) => {
                km.set_group(self.group);
                self.keymap = Some(km);
                self.refresh_rows();
            }
            None => eprintln!("nebulakeys: could not parse the system keymap"),
        }
        self.dirty = true;
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        let Some(surface) = self.surface() else { return };
        for event in events {
            if event.surface != surface {
                continue;
            }
            // Only these two bring a position. With the others the toolkit
            // repeats the last one, which may be from before we moved.
            if matches!(event.kind, PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. }) {
                self.mouse_pos = event.position;
            }
            self.pointer_pos = self.mouse_pos;
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.pointer_serial = serial;
                    self.on_motion();
                    self.set_cursor(self.hover);
                }
                PointerEventKind::Leave { .. } => {
                    self.clip_down = None;
                    if self.mode_menu.take().is_some() || self.clip_menu.take().is_some() {
                        self.dirty = true;
                    }
                    if self.drag.is_none() {
                        self.hover = None;
                        self.dirty = true;
                    }
                }
                PointerEventKind::Motion { .. } => self.on_motion(),
                PointerEventKind::Press { button, serial, .. } => {
                    self.press_serial = serial;
                    self.above_menu_again();
                    self.on_press(button);
                }
                PointerEventKind::Release { .. } => self.on_release(),
                // A wheel scrolls the emoji pane: the rail under the
                // pointer, else the grid — a couple of rows per click,
                // or the touchpad's pixel stream.
                PointerEventKind::Axis { vertical, .. } => {
                    // The tour swallows input — nothing scrolls under it.
                    // A wheel scrolls the clipboard picker while it's
                    // up — pixel deltas direct, a click about a row.
                    if self.tutorial.is_none() && self.clip_menu.is_some() {
                        if let Some((_, line_h, max_scroll, _)) = self.clip_menu_layout() {
                            let step = vertical.absolute as f32 + vertical.discrete as f32 * (line_h + layout::PAD * 1.5);
                            self.clip_scroll = (self.clip_scroll + step).clamp(0.0, max_scroll);
                            self.dirty = true;
                        }
                    } else if self.pane_active.as_deref() == Some("emoji") {
                        let (px, py) = (self.pointer_pos.0 as f32, self.pointer_pos.1 as f32);
                        if let Some(rail) = self.emoji_rail()
                            && rail.contains(px, py)
                        {
                            let steps = vertical.absolute / self.rail_cell_px() + vertical.discrete as f64;
                            self.rail_scroll = (self.rail_scroll + steps).clamp(0.0, self.rail_max_scroll());
                        } else {
                            let rows = vertical.absolute / self.emoji_unit_h() + vertical.discrete as f64 * 2.0;
                            self.emoji_scroll = (self.emoji_scroll + rows).clamp(0.0, self.emoji_max_scroll());
                        }
                        self.dirty = true;
                    }
                }
            }
        }
    }
}

/// A finger works like the left mouse button: a tap is a click, a long press
/// is a long press, and dragging the grip moves the keyboard.
impl TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        serial: u32,
        _: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        position: (f64, f64),
    ) {
        let ours = self.surface().is_some_and(|s| s == surface);
        if !ours || self.drag.is_some() || (self.finger.is_none() && self.pressed.is_some()) {
            return;
        }
        self.press_serial = serial;
        if self.finger.is_some() || !self.other_fingers.is_empty() {
            // Only on what types: a thumb that slips onto a gap, the grip or ×
            // must not move or hide the keyboard.
            if !matches!(self.hit(position), Some(Target::Key(..) | Target::Suggestion(_) | Target::Esc)) {
                return;
            }
            self.next_finger();
        }
        self.finger = Some(id);
        self.above_menu_again();
        self.hover = None;
        self.pointer_pos = position;
        self.on_press(BTN_LEFT);
    }

    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: u32, _: u32, id: i32) {
        if self.finger == Some(id) {
            self.on_release();
            self.finger = None;
        }
        self.release_other_fingers(Some(id));
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: u32, id: i32, position: (f64, f64)) {
        if self.finger == Some(id) {
            self.pointer_pos = position;
            self.on_motion();
        }
    }

    fn shape(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: i32, _: f64, _: f64) {}

    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: i32, _: f64) {}

    /// KWin took the touch (a gesture, say): end the press without typing.
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {
        self.touch_cancel();
    }
}

impl RelativePointerHandler for App {
    fn relative_pointer_motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpRelativePointerV1,
        _: &wl_pointer::WlPointer,
        event: RelativeMotionEvent,
    ) {
        self.on_relative_motion(event.delta);
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
