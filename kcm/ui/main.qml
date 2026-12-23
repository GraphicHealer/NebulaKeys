/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCMUtils

KCMUtils.SimpleKCM {
    id: root

    implicitWidth: Kirigami.Units.gridUnit * 35
    implicitHeight: Kirigami.Units.gridUnit * 30

    ColumnLayout {
        spacing: 0

        Kirigami.NavigationTabBar {
            Layout.fillWidth: true
            Kirigami.Theme.inherit: false
            Kirigami.Theme.colorSet: Kirigami.Theme.Window

            actions: [
                Kirigami.Action {
                    icon.name: "configure"
                    text: i18n("General")
                    checked: loader.sourceComponent === generalTab
                    onTriggered: {
                        loader.sourceComponent = generalTab;
                        checked = true;
                    }
                },
                Kirigami.Action {
                    icon.name: "input-keyboard"
                    text: i18n("Keys")
                    checked: loader.sourceComponent === keysTab
                    onTriggered: {
                        loader.sourceComponent = keysTab;
                        checked = true;
                    }
                },
                Kirigami.Action {
                    icon.name: "tools-check-spelling"
                    text: i18n("Typing")
                    checked: loader.sourceComponent === typingTab
                    onTriggered: {
                        loader.sourceComponent = typingTab;
                        checked = true;
                    }
                },
                Kirigami.Action {
                    icon.name: "input-touchpad"
                    text: i18n("Gestures & Feedback")
                    checked: loader.sourceComponent === gesturesTab
                    onTriggered: {
                        loader.sourceComponent = gesturesTab;
                        checked = true;
                    }
                },
                Kirigami.Action {
                    icon.name: "preferences-other"
                    text: i18n("Advanced")
                    checked: loader.sourceComponent === advancedTab
                    onTriggered: {
                        loader.sourceComponent = advancedTab;
                        checked = true;
                    }
                }
            ]
        }

        Loader {
            id: loader
            Layout.fillWidth: true
            Layout.fillHeight: true
            sourceComponent: generalTab
        }
    }

    Component { id: generalTab; GeneralTab {} }
    Component { id: keysTab; KeysTab {} }
    Component { id: typingTab; TypingTab {} }
    Component { id: gesturesTab; GesturesTab {} }
    Component { id: advancedTab; AdvancedTab {} }
}
