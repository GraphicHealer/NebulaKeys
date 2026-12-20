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
        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Layout:")
            text: i18n("Function row (F1–F12, Home, End, Del)")
            checked: kcm.settings.function_row === true
            onToggled: kcm.set("function_row", checked)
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

        Controls.CheckBox {
            Kirigami.FormData.label: i18n("Show automatically:")
            text: i18n("When a text field is selected")
            checked: kcm.settings.auto_show === true
            onToggled: kcm.set("auto_show", checked)
        }
        Controls.CheckBox {
            text: i18n("Only in tablet mode")
            enabled: kcm.settings.auto_show === true
            checked: kcm.settings.auto_show_tablet_only === true
            onToggled: kcm.set("auto_show_tablet_only", checked)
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
