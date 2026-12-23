/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Layouts

import org.kde.kirigamiaddons.formcard as FormCard

ColumnLayout {
    spacing: 0

    FormCard.FormHeader {
        title: i18n("Layout")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormComboBoxDelegate {
            text: i18n("Mode:")
            model: [i18n("Floating window"), i18n("Floating split"), i18n("Docked at the bottom"), i18n("Docked split")]
            currentIndex: kcm.settings.mode === "docked" ? (kcm.settings.split === true ? 3 : 2) : (kcm.settings.split === true ? 1 : 0)
            onActivated: {
                kcm.set("mode", currentIndex >= 2 ? "docked" : "floating")
                kcm.set("split", currentIndex === 1 || currentIndex === 3)
            }
        }
        FormCard.FormComboBoxDelegate {
            text: i18n("Dock layout:")
            visible: kcm.settings.mode === "docked" && kcm.settings.split !== true
            model: [i18n("Centered key area"), i18n("Stretched across the screen")]
            property list<string> values: ["centered", "full"]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.dock_layout))
            onActivated: kcm.set("dock_layout", values[currentIndex])
        }
        FormCard.FormComboBoxDelegate {
            text: i18n("Theme:")
            property list<string> values: ["dark", "light", "system-colors"]
            model: [i18n("Dark"), i18n("Light"), i18n("Match system theme")]
            currentIndex: values.indexOf(kcm.settings.theme)
            onActivated: kcm.set("theme", values[currentIndex])
        }
        FormCard.FormSliderDelegate {
            label: i18n("Opacity:")
            from: 0.3
            to: 1.0
            value: kcm.settings.opacity ?? 0.88
            valueText: Math.round(value * 100) + "%"
            onMoved: kcm.set("opacity", Math.round(value * 100) / 100)
        }
    }

    FormCard.FormHeader {
        title: i18n("Behavior")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Adapt the layout to the field (numpad, email, URL)")
            checked: kcm.settings.adaptive_layouts === true
            onToggled: kcm.set("adaptive_layouts", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Show the keyboard when a text field is selected")
            checked: kcm.settings.auto_show === true
            onToggled: kcm.set("auto_show", checked)
        }
        FormCard.FormCheckDelegate {
            id: tabletOnlyCheck
            text: i18n("Only in tablet mode")
            // Hidden where tablet mode can't exist — but kept visible if it
            // is on there, so the setting that blocks every open can be found.
            visible: kcm.tabletModeAvailable || checked
            enabled: kcm.settings.auto_show === true
            checked: kcm.settings.auto_show_tablet_only === true
            onToggled: kcm.set("auto_show_tablet_only", checked)
        }
        FormCard.FormTextDelegate {
            visible: !kcm.tabletModeAvailable && tabletOnlyCheck.checked
            text: i18n("This machine can't enter tablet mode — with this on, the keyboard never opens automatically.")
        }
        FormCard.FormTextDelegate {
            visible: !kcm.touchAvailable
            text: i18n("No touchscreen or pen detected — every gesture works with the mouse, but tapping a field to open the keyboard needs touch or stylus input.")
        }
    }

    FormCard.FormHeader {
        title: i18n("Keyboard")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormButtonDelegate {
            text: i18n("Show the keyboard")
            icon.name: "input-keyboard-virtual-on"
            enabled: kcm.running
            onClicked: kcm.sendCommand("--show")
        }
        FormCard.FormButtonDelegate {
            text: i18n("Hide the keyboard")
            icon.name: "input-keyboard-virtual-off"
            enabled: kcm.running
            onClicked: kcm.sendCommand("--hide")
        }
        FormCard.FormButtonDelegate {
            text: i18n("Replay tutorial")
            icon.name: "help-contents"
            enabled: kcm.running
            onClicked: kcm.sendCommand("--tutorial")
        }
        FormCard.FormTextDelegate {
            visible: !kcm.running
            text: i18n("NebulaKeys isn't running — settings apply the next time it starts.")
        }
        FormCard.FormTextDelegate {
            text: i18n("Version")
            description: kcm.version
        }
        FormCard.FormTextDelegate {
            text: i18n("Config file")
            description: kcm.configPath
        }
    }
}
