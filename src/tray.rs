//! System tray icon (StatusNotifierItem).

use ksni::blocking::{Handle, TrayMethods};
use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::config::{Config, ThemeChoice};
use crate::Msg;

pub struct Tray {
    pub visible: bool,
    pub suggestions: bool,
    pub function_row: bool,
    pub auto_show: bool,
    /// Whether KWin runs us as its virtual keyboard: auto-show needs that.
    pub input_method: bool,
    pub theme: ThemeChoice,
    tx: Sender<Msg>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "pointkeys".into()
    }
    fn title(&self) -> String {
        "PointKeys".into()
    }
    fn icon_name(&self) -> String {
        "input-keyboard-virtual".into()
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(Msg::Toggle);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: if self.visible { "Hide" } else { "Show" }.into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Word suggestions".into(),
                checked: self.suggestions,
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::Suggestions(!tray.suggestions));
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Function row".into(),
                checked: self.function_row,
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::FunctionRow(!tray.function_row));
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Show when a text field is selected".into(),
                checked: self.auto_show && self.input_method,
                enabled: self.input_method,
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::AutoShow(!tray.auto_show));
                }),
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: "Theme".into(),
                submenu: vec![RadioGroup {
                    selected: ThemeChoice::ALL.iter().position(|t| *t == self.theme).unwrap_or(0),
                    select: Box::new(|tray: &mut Self, index| {
                        let _ = tray.tx.send(Msg::Theme(ThemeChoice::ALL[index]));
                    }),
                    options: ["Dark", "Light", "Match system theme"]
                        .into_iter()
                        .map(|label| RadioItem { label: label.into(), ..Default::default() })
                        .collect(),
                }
                .into()],
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "About".into(),
                icon_name: "help-about".into(),
                activate: Box::new(|tray: &mut Self| show_about(&tray.tx, tray.visible)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(Msg::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn(tx: Sender<Msg>, config: &Config, input_method: bool) -> Option<Handle<Tray>> {
    // KWin starts us before kded6 owns the StatusNotifierWatcher at login;
    // wait for it to appear instead of giving up on the icon.
    let tray = Tray {
        visible: config.start_visible,
        suggestions: config.suggestions,
        function_row: config.function_row,
        auto_show: config.auto_show,
        input_method,
        theme: config.theme,
        tx,
    };
    match tray.assume_sni_available(true).spawn() {
        Ok(handle) => Some(handle),
        Err(err) => {
            eprintln!("pointkeys: no tray icon ({err})");
            None
        }
    }
}

const ABOUT_HTML: &str = concat!(
    "<h3>PointKeys ",
    env!("CARGO_PKG_VERSION"),
    "</h3><p>",
    env!("CARGO_PKG_DESCRIPTION"),
    ".</p><p>Copyright © 2026 dlnkd. MIT License.</p>",
    "<p><small>Word list: FrequencyWords by Hermit Dave, CC BY-SA 4.0.<br>",
    "Next words: Tatoeba, CC BY 2.0 FR.<br>",
    "Inspired by vboard by mdev588 and Archisman Panigrahi.</small></p>",
);

const ABOUT_TEXT: &str = concat!(
    env!("CARGO_PKG_DESCRIPTION"),
    ".\n",
    env!("CARGO_PKG_REPOSITORY"),
    "\nCopyright © 2026 dlnkd. MIT License.",
    "\nWord list: FrequencyWords by Hermit Dave, CC BY-SA 4.0.",
    "\nNext words: Tatoeba, CC BY 2.0 FR.",
    "\nInspired by vboard by mdev588 and Archisman Panigrahi.",
);

/// KDE's kdialog draws the About box, so PointKeys needs no window code of
/// its own; it ships with Plasma. Without it, fall back to a notification.
/// Its message box doesn't open links, so the website gets its own button.
/// The keyboard sits on the overlay layer, above every window, so it steps
/// aside while the dialog is open.
fn show_about(tx: &Sender<Msg>, keyboard_visible: bool) {
    let child = std::process::Command::new("kdialog")
        .args(["--title", "About PointKeys", "--icon", "input-keyboard-virtual"])
        .args(["--yes-label", "Website", "--no-label", "Close", "--yesno", ABOUT_HTML])
        .spawn();
    match child {
        Ok(mut child) => {
            if keyboard_visible {
                let _ = tx.send(Msg::Hide);
            }
            let tx = tx.clone();
            std::thread::spawn(move || {
                let website = child.wait().is_ok_and(|status| status.success());
                if keyboard_visible {
                    let _ = tx.send(Msg::Show);
                }
                // xdg-open can stay until the browser it started exits.
                if website {
                    let _ = std::process::Command::new("xdg-open").arg(env!("CARGO_PKG_REPOSITORY")).status();
                }
            });
        }
        Err(_) => crate::kde::notify(concat!("PointKeys ", env!("CARGO_PKG_VERSION")), ABOUT_TEXT),
    }
}
