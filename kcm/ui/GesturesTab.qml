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
        title: i18n("Gestures")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Slide on the spacebar to move the cursor")
            checked: kcm.settings.spacebar_cursor === true
            onToggled: kcm.set("spacebar_cursor", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Speed up as the slide gets longer")
            visible: kcm.settings.spacebar_cursor === true
            checked: kcm.settings.spacebar_accel === true
            onToggled: kcm.set("spacebar_accel", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Slide left on Backspace to delete a word")
            checked: kcm.settings.backspace_swipe === true
            onToggled: kcm.set("backspace_swipe", checked)
        }
        FormCard.FormCheckDelegate {
            text: i18n("Hold an arrow for Home/End/PgUp/PgDn")
            checked: kcm.settings.arrow_nav === true
            onToggled: kcm.set("arrow_nav", checked)
        }
    }

    FormCard.FormHeader {
        title: i18n("Feedback")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            visible: kcm.soundAvailable
            text: i18n("Click sound on key press")
            checked: kcm.settings.key_sound === true
            onToggled: kcm.set("key_sound", checked)
        }
        FormCard.FormSliderDelegate {
            visible: kcm.soundAvailable
            enabled: kcm.settings.key_sound === true
            label: i18n("Volume:")
            from: 0
            to: 100
            stepSize: 5
            value: kcm.settings.key_sound_volume ?? 50
            valueText: value + "%"
            onMoved: kcm.set("key_sound_volume", Math.round(value))
        }
        FormCard.FormCheckDelegate {
            visible: kcm.vibrateAvailable
            text: i18n("Vibrate on key press")
            checked: kcm.settings.key_vibrate === true
            onToggled: kcm.set("key_vibrate", checked)
        }
        FormCard.FormTextDelegate {
            visible: !kcm.soundAvailable || !kcm.vibrateAvailable
            text: !kcm.soundAvailable && !kcm.vibrateAvailable
                ? i18n("No audio player (pw-play, paplay or aplay) and no vibration hardware or feedbackd service found — feedback is unavailable on this system.")
                : (!kcm.soundAvailable
                    ? i18n("No audio player found (pw-play, paplay or aplay) — key sounds can't play on this system.")
                    : i18n("No vibration hardware or feedbackd service found — vibration has no effect on this system."))
        }
    }
}
