/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCMUtils

KCMUtils.SimpleKCM {
    id: root

    QtObject {
        id: tapMods
        function has(name) {
            return (" " + (kcm.settings.tap_modifiers || "") + " ").match("[ ,]" + name + "[ ,]") !== null
        }
        function setMod(name, on) {
            let list = (kcm.settings.tap_modifiers || "").split(/[ ,]+/).filter(s => s.length)
            if (on && !list.includes(name)) list.push(name)
            if (!on) list = list.filter(s => s !== name)
            kcm.set("tap_modifiers", list.join(" "))
        }
    }

    Kirigami.PromptDialog {
        id: forgetDialog
        title: i18n("Forget learned words")
        subtitle: i18n("Clear the words and word pairs NebulaKeys learned from your typing? Suggestions go back to the built-in dictionary.")
        standardButtons: Kirigami.Dialog.Ok | Kirigami.Dialog.Cancel
        onAccepted: kcm.forgetLearned()
    }

    Kirigami.FormLayout {
        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Suggestions:")
            text: i18n("Suggest words as I type")
            checked: kcm.settings.suggestions === true
            onToggled: kcm.set("suggestions", checked)
        }
        Controls.CheckBox {
            text: i18n("Learn from my typing")
            enabled: kcm.settings.suggestions === true
            checked: kcm.settings.learning === true
            onToggled: kcm.set("learning", checked)
        }
        Controls.Button {
            text: i18n("Forget learned words…")
            icon.name: "edit-clear-history"
            onClicked: forgetDialog.open()
        }

        Kirigami.Separator {
            Kirigami.FormData.isSection: true
        }

        Controls.ComboBox {
            Kirigami.FormData.label: i18n("Theme:")
            property list<string> values: ["dark", "light", "system-colors"]
            model: [i18n("Dark"), i18n("Light"), i18n("Match system theme")]
            currentIndex: values.indexOf(kcm.settings.theme)
            onActivated: kcm.set("theme", values[currentIndex])
        }
        Controls.ComboBox {
            Kirigami.FormData.label: i18n("Mode:")
            property list<string> values: ["floating", "docked"]
            model: [i18n("Floating window"), i18n("Docked at the bottom")]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.mode))
            onActivated: kcm.set("mode", values[currentIndex])
        }
        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Layout:")
            text: i18n("Top row (function or media keys)")
            checked: kcm.settings.function_row === true
            onToggled: kcm.set("function_row", checked)
        }
        Controls.ComboBox {
            visible: kcm.settings.function_row === true
            property list<string> values: ["media", "fn"]
            model: [i18n("Media keys"), i18n("F1–F12, PrtSc, Ins, Del")]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.function_row_mode))
            onActivated: kcm.set("function_row_mode", values[currentIndex])
        }
        RowLayout {
            visible: kcm.settings.function_row === true && kcm.settings.function_row_mode === "media"
            spacing: Kirigami.Units.smallSpacing
            Controls.TextField {
                Layout.fillWidth: true
                text: kcm.settings.function_row_keys || ""
                placeholderText: i18n("mute volumedown volumeup …")
                onEditingFinished: kcm.set("function_row_keys", text)
            }
            Controls.Button {
                text: i18n("Reset")
                onClicked: kcm.set("function_row_keys",
                    "brightnessdown brightnessup kbdillumtoggle previoussong playpause nextsong " +
                    "mute volumedown volumeup sysrq insert delete rfkill sleep search")
            }
        }
        Controls.Label {
            visible: kcm.settings.function_row === true && kcm.settings.function_row_mode === "media"
            wrapMode: Text.WordWrap
            Layout.maximumWidth: Kirigami.Units.gridUnit * 24
            text: i18n("Space-separated evdev key names, e.g. mute, playpause, brightnessup.")
        }
        Controls.CheckBox {
            text: i18n("Split layout (thumb clusters)")
            checked: kcm.settings.split === true
            onToggled: kcm.set("split", checked)
        }
        Controls.CheckBox {
            text: i18n("Adapt the layout to the field (numpad, email, URL)")
            checked: kcm.settings.adaptive_layouts === true
            onToggled: kcm.set("adaptive_layouts", checked)
        }
        Controls.CheckBox {
            text: i18n("Symbols pane (?123)")
            checked: kcm.settings.symbols_enabled === true
            onToggled: kcm.set("symbols_enabled", checked)
        }
        Controls.CheckBox {
            text: i18n("Show the pressed key above it (key preview)")
            checked: kcm.settings.key_preview === true
            onToggled: kcm.set("key_preview", checked)
        }
        Controls.ComboBox {
            visible: kcm.settings.symbols_enabled === true
            property list<string> values: ["default", "programming", "cmd"]
            model: [i18n("Default"), i18n("Programming"), i18n("Command line")]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.symbols_preset))
            onActivated: kcm.set("symbols_preset", values[currentIndex])
        }
        RowLayout {
            Kirigami.FormData.label: i18n("Opacity:")
            Controls.Slider {
                id: opacitySlider
                Layout.fillWidth: true
                from: 0.3
                to: 1.0
                value: kcm.settings.opacity ?? 0.88
                onMoved: kcm.set("opacity", Math.round(value * 100) / 100)
            }
            Controls.Label {
                text: Math.round(opacitySlider.value * 100) + "%"
            }
        }

        Kirigami.Separator {
            Kirigami.FormData.isSection: true
        }

        Controls.ComboBox {
            Kirigami.FormData.label: i18n("Modifiers:")
            property list<string> values: ["toggle", "classic"]
            model: [i18n("Tap to switch (single-tap mode)"), i18n("Hold to switch (classic)")]
            currentIndex: values.indexOf(kcm.settings.modifier_tap)
            onActivated: kcm.set("modifier_tap", values[currentIndex])
        }
        RowLayout {
            Kirigami.FormData.label: i18n("Tap to switch:")
            visible: kcm.settings.modifier_tap === "toggle"
            spacing: Kirigami.Units.smallSpacing
            Repeater {
                model: [
                    {name: "shift", label: i18n("Shift")},
                    {name: "ctrl", label: i18n("Ctrl")},
                    {name: "alt", label: i18n("Alt")},
                    {name: "altgr", label: i18n("AltGr")},
                    {name: "super", label: i18n("Super")}
                ]
                Controls.CheckBox {
                    required property var modelData
                    text: modelData.label
                    checked: tapMods.has(modelData.name)
                    onToggled: tapMods.setMod(modelData.name, checked)
                }
            }
            Controls.Label {
                text: i18n("(others fire once on tap, arm on hold)")
                wrapMode: Text.WordWrap
            }
        }
        RowLayout {
            visible: kcm.settings.modifier_tap === "toggle"
            spacing: Kirigami.Units.smallSpacing
            Controls.Label {
                text: i18n("Double-tap Shift for caps within")
            }
            Controls.SpinBox {
                from: 100
                to: 1000
                stepSize: 50
                value: kcm.settings.caps_double_tap_ms ?? 300
                onValueModified: kcm.set("caps_double_tap_ms", value)
            }
            Controls.Label {
                text: i18n("ms")
            }
        }
        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Press and hold:")
            text: i18n("Hint at touch-&&-hold alternates")
            checked: kcm.settings.hold_alternates === true
            onToggled: kcm.set("hold_alternates", checked)
        }
        Controls.CheckBox {
            text: i18n("Hold an arrow for Home/End/PgUp/PgDn")
            checked: kcm.settings.arrow_nav === true
            onToggled: kcm.set("arrow_nav", checked)
        }
        Controls.CheckBox {
            text: i18n("Hint at symbols already on the board")
            checked: kcm.settings.symbol_hints === true
            onToggled: kcm.set("symbol_hints", checked)
        }
        Controls.CheckBox {
            text: i18n("Hold “.” for punctuation")
            checked: kcm.settings.punct_hold === true
            onToggled: kcm.set("punct_hold", checked)
        }
        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Smart typing:")
            text: i18n("Capitalize the first letter of a sentence")
            checked: kcm.settings.auto_caps === true
            onToggled: kcm.set("auto_caps", checked)
        }
        Controls.CheckBox {
            text: i18n("Double space for a period")
            checked: kcm.settings.double_space_period === true
            onToggled: kcm.set("double_space_period", checked)
        }
        Controls.CheckBox {
            text: i18n("Slide on the spacebar to move the cursor")
            checked: kcm.settings.spacebar_cursor === true
            onToggled: kcm.set("spacebar_cursor", checked)
        }
        RowLayout {
            visible: kcm.settings.spacebar_cursor === true
            spacing: Kirigami.Units.smallSpacing
            Controls.CheckBox {
                text: i18n("Speed up as the slide gets longer")
                checked: kcm.settings.spacebar_accel === true
                onToggled: kcm.set("spacebar_accel", checked)
            }
            Controls.SpinBox {
                enabled: kcm.settings.spacebar_accel === true
                from: 1
                to: 10
                value: kcm.settings.spacebar_accel_level ?? 5
                onValueModified: kcm.set("spacebar_accel_level", value)
            }
        }
        Controls.CheckBox {
            text: i18n("Slide left on Backspace to delete a word")
            checked: kcm.settings.backspace_swipe === true
            onToggled: kcm.set("backspace_swipe", checked)
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            Controls.Label {
                text: i18n("Slides start after")
            }
            Controls.SpinBox {
                from: 0
                to: 50
                value: kcm.settings.swipe_deadzone ?? 12
                onValueModified: kcm.set("swipe_deadzone", value)
            }
            Controls.Label {
                text: i18n("px; a Backspace word needs")
            }
            Controls.SpinBox {
                enabled: kcm.settings.backspace_swipe === true
                from: 10
                to: 200
                stepSize: 2
                value: kcm.settings.backspace_swipe_distance ?? 48
                onValueModified: kcm.set("backspace_swipe_distance", value)
            }
            Controls.Label {
                text: i18n("px more")
            }
        }
        RowLayout {
            Kirigami.FormData.label: i18n("Key repeat:")
            spacing: Kirigami.Units.smallSpacing
            Controls.Label {
                text: i18n("after")
            }
            Controls.SpinBox {
                from: 100
                to: 2000
                stepSize: 50
                value: kcm.settings.key_repeat_delay ?? 400
                onValueModified: kcm.set("key_repeat_delay", value)
            }
            Controls.Label {
                text: i18n("ms, then every")
            }
            Controls.SpinBox {
                from: 20
                to: 500
                stepSize: 10
                value: kcm.settings.key_repeat_interval ?? 100
                onValueModified: kcm.set("key_repeat_interval", value)
            }
            Controls.Label {
                text: i18n("ms")
            }
        }

        Kirigami.Separator {
            Kirigami.FormData.isSection: true
        }

        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Feedback:")
            visible: kcm.soundAvailable
            text: i18n("Click sound on key press")
            checked: kcm.settings.key_sound === true
            onToggled: kcm.set("key_sound", checked)
        }
        RowLayout {
            visible: kcm.soundAvailable
            spacing: Kirigami.Units.smallSpacing
            Controls.Slider {
                id: volumeSlider
                enabled: kcm.settings.key_sound === true
                Layout.fillWidth: true
                from: 0
                to: 100
                stepSize: 5
                value: kcm.settings.key_sound_volume ?? 50
                onMoved: kcm.set("key_sound_volume", Math.round(value))
            }
            Controls.Label {
                text: volumeSlider.value + "%"
            }
        }
        Controls.CheckBox {
            Kirigami.FormData.label: kcm.soundAvailable ? "" : i18n("Feedback:")
            visible: kcm.vibrateAvailable
            text: i18n("Vibrate on key press")
            checked: kcm.settings.key_vibrate === true
            onToggled: kcm.set("key_vibrate", checked)
        }
        RowLayout {
            visible: kcm.vibrateAvailable
            spacing: Kirigami.Units.smallSpacing
            Controls.SpinBox {
                enabled: kcm.settings.key_vibrate === true
                from: 5
                to: 200
                stepSize: 5
                value: kcm.settings.key_vibrate_ms ?? 20
                onValueModified: kcm.set("key_vibrate_ms", value)
            }
            Controls.Label {
                text: i18n("ms")
            }
        }
        Controls.Label {
            Kirigami.FormData.label: (!kcm.soundAvailable && !kcm.vibrateAvailable) ? i18n("Feedback:") : ""
            visible: !kcm.soundAvailable || !kcm.vibrateAvailable
            wrapMode: Text.WordWrap
            Layout.maximumWidth: Kirigami.Units.gridUnit * 24
            text: !kcm.soundAvailable && !kcm.vibrateAvailable
                ? i18n("No audio player (pw-play, paplay or aplay) and no vibration hardware or feedbackd service found — feedback is unavailable on this system.")
                : (!kcm.soundAvailable
                    ? i18n("No audio player found (pw-play, paplay or aplay) — key sounds can't play on this system.")
                    : i18n("No vibration hardware or feedbackd service found — vibration has no effect on this system."))
        }

        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Show automatically:")
            text: i18n("When a text field is selected")
            checked: kcm.settings.auto_show === true
            onToggled: kcm.set("auto_show", checked)
        }
        Controls.CheckBox {
            id: tabletOnlyCheck
            text: i18n("Only in tablet mode")
            // Hidden where tablet mode can't exist — but kept visible if it
            // is on there, so the setting that blocks every open can be found.
            visible: kcm.tabletModeAvailable || checked
            enabled: kcm.settings.auto_show === true
            checked: kcm.settings.auto_show_tablet_only === true
            onToggled: kcm.set("auto_show_tablet_only", checked)
        }
        Controls.Label {
            visible: !kcm.tabletModeAvailable && tabletOnlyCheck.checked
            wrapMode: Text.WordWrap
            Layout.maximumWidth: Kirigami.Units.gridUnit * 24
            text: i18n("This machine can't enter tablet mode — with this on, the keyboard never opens automatically.")
        }
        Controls.Label {
            visible: !kcm.touchAvailable
            wrapMode: Text.WordWrap
            Layout.maximumWidth: Kirigami.Units.gridUnit * 24
            text: i18n("No touchscreen or pen detected — every gesture works with the mouse, but tapping a field to open the keyboard needs touch or stylus input.")
        }

        Kirigami.Separator {
            Kirigami.FormData.isSection: true
        }

        RowLayout {
            Kirigami.FormData.label: i18n("Keyboard:")
            spacing: Kirigami.Units.smallSpacing
            Controls.Button {
                text: i18n("Show")
                enabled: kcm.running
                onClicked: kcm.sendCommand("--show")
            }
            Controls.Button {
                text: i18n("Hide")
                enabled: kcm.running
                onClicked: kcm.sendCommand("--hide")
            }
        }
        Controls.Label {
            visible: !kcm.running
            Kirigami.FormData.isSection: true
            text: i18n("NebulaKeys isn't running — settings apply the next time it starts.")
            wrapMode: Text.WordWrap
            Layout.maximumWidth: Kirigami.Units.gridUnit * 20
        }
        Controls.Label {
            Kirigami.FormData.label: i18n("Version:")
            text: kcm.version
        }
        Controls.Label {
            Kirigami.FormData.label: i18n("Config file:")
            text: kcm.configPath
        }
    }
}
