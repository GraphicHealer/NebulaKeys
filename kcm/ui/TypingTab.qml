/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard

Item {
    implicitWidth: column.implicitWidth
    implicitHeight: column.implicitHeight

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

    ColumnLayout {
        id: column
        width: parent.width
        spacing: 0

    FormCard.FormHeader {
        title: i18n("Suggestions")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Suggest words as I type")
            checked: kcm.settings.suggestions === true
            onToggled: kcm.set("suggestions", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Learn from my typing")
            enabled: kcm.settings.suggestions === true
            checked: kcm.settings.learning === true
            onToggled: kcm.set("learning", checked)
        }
        FormCard.FormButtonDelegate {
            text: i18n("Forget learned words…")
            icon.name: "edit-clear-history"
            onClicked: forgetDialog.open()
        }
    }

    FormCard.FormHeader {
        title: i18n("Smart typing")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Capitalize the first letter of a sentence")
            checked: kcm.settings.auto_caps === true
            onToggled: kcm.set("auto_caps", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Double space for a period")
            checked: kcm.settings.double_space_period === true
            onToggled: kcm.set("double_space_period", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Hold “.” for punctuation")
            checked: kcm.settings.punct_hold === true
            onToggled: kcm.set("punct_hold", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Alt + digits types altcodes (Alt + “+” for hex)")
            checked: kcm.settings.altcodes === true
            onToggled: kcm.set("altcodes", checked)
        }
    }

    FormCard.FormHeader {
        title: i18n("Modifiers")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormComboBoxDelegate {
            text: i18n("Modifier taps:")
            property list<string> values: ["toggle", "classic"]
            model: [i18n("Tap to switch (single-tap mode)"), i18n("Hold to switch (classic)")]
            currentIndex: values.indexOf(kcm.settings.modifier_tap)
            onActivated: kcm.set("modifier_tap", values[currentIndex])
        }
        Repeater {
            model: [
                {name: "shift", label: i18n("Shift")},
                {name: "ctrl", label: i18n("Ctrl")},
                {name: "alt", label: i18n("Alt")},
                {name: "altgr", label: i18n("AltGr")},
                {name: "super", label: i18n("Super")}
            ]
            FormCard.FormCheckDelegate {
                required property var modelData
                visible: kcm.settings.modifier_tap === "toggle"
                text: i18n("Tap to switch: %1", modelData.label)
                checked: tapMods.has(modelData.name)
                onToggled: tapMods.setMod(modelData.name, checked)
            }
        }
        FormCard.FormTextDelegate {
            visible: kcm.settings.modifier_tap === "toggle"
            text: i18n("(other modifiers fire once on tap, arm on hold)")
        }
        FormCard.FormCheckDelegate {
            text: i18n("Hint at touch & hold alternates")
            checked: kcm.settings.hold_alternates === true
            onToggled: kcm.set("hold_alternates", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Hint at symbols already on the board")
            checked: kcm.settings.symbol_hints === true
            onToggled: kcm.set("symbol_hints", checked)
        }
    }
    }
}
