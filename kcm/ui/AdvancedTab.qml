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
        title: i18n("Timing")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormSpinBoxDelegate {
            label: i18n("Caps-lock double-tap window (ms)")
            from: 100
            to: 1000
            stepSize: 50
            value: kcm.settings.caps_double_tap_ms ?? 300
            onValueModified: kcm.set("caps_double_tap_ms", value)
        }
        FormCard.FormSpinBoxDelegate {
            label: i18n("Key repeat delay (ms)")
            from: 100
            to: 2000
            stepSize: 50
            value: kcm.settings.key_repeat_delay ?? 400
            onValueModified: kcm.set("key_repeat_delay", value)
        }
        FormCard.FormSpinBoxDelegate {
            label: i18n("Key repeat interval (ms)")
            from: 20
            to: 500
            stepSize: 10
            value: kcm.settings.key_repeat_interval ?? 100
            onValueModified: kcm.set("key_repeat_interval", value)
        }
        FormCard.FormSpinBoxDelegate {
            label: i18n("Vibration length (ms)")
            enabled: kcm.settings.key_vibrate === true && kcm.vibrateAvailable
            from: 5
            to: 200
            stepSize: 5
            value: kcm.settings.key_vibrate_ms ?? 20
            onValueModified: kcm.set("key_vibrate_ms", value)
        }
    }

    FormCard.FormHeader {
        title: i18n("Gestures")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormSpinBoxDelegate {
            label: i18n("Gesture deadzone (px)")
            description: i18n("How far a finger travels before a slide counts as a gesture")
            from: 0
            to: 50
            value: kcm.settings.swipe_deadzone ?? 12
            onValueModified: kcm.set("swipe_deadzone", value)
        }
        FormCard.FormSpinBoxDelegate {
            label: i18n("Backspace word-swipe distance (px)")
            enabled: kcm.settings.backspace_swipe === true
            from: 10
            to: 200
            stepSize: 2
            value: kcm.settings.backspace_swipe_distance ?? 48
            onValueModified: kcm.set("backspace_swipe_distance", value)
        }
        FormCard.FormSpinBoxDelegate {
            label: i18n("Spacebar slide speed")
            description: i18n("Cursor acceleration while sliding, 1–10")
            enabled: kcm.settings.spacebar_accel === true
            from: 1
            to: 10
            value: kcm.settings.spacebar_accel_level ?? 5
            onValueModified: kcm.set("spacebar_accel_level", value)
        }
    }

    FormCard.FormHeader {
        title: i18n("Login screen")
        visible: kcm.loginScreen !== "unsupported"
    }
    FormCard.FormCard {
        Layout.fillWidth: true
        visible: kcm.loginScreen !== "unsupported"

        FormCard.FormCheckDelegate {
            text: i18n("Use NebulaKeys on the login screen")
            description: i18n("Type your password on a touch screen before signing in. Nothing typed there is ever learned.")
            enabled: kcm.loginScreen === "enabled" || kcm.loginScreen === "disabled"
            checked: kcm.loginScreen === "enabled"
            onToggled: kcm.setLoginScreen(checked)
        }
        FormCard.FormTextDelegate {
            visible: kcm.loginScreen === "needs-system-install"
            text: i18n("Only a system-wide install can run on the login screen — reinstall with install.sh (no --user) or a package.")
        }
    }
}
