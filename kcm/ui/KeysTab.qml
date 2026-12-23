/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */

import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.kirigamiaddons.formcard as FormCard

Item {
    implicitWidth: column.implicitWidth
    implicitHeight: column.implicitHeight

    ColumnLayout {
        id: column
        width: parent.width
        spacing: 0

    FormCard.FormHeader {
        title: i18n("Top row")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Top row (function or media keys)")
            checked: kcm.settings.function_row === true
            onToggled: kcm.set("function_row", checked)
        }
        FormCard.FormComboBoxDelegate {
            text: i18n("Row content:")
            visible: kcm.settings.function_row === true
            property list<string> values: ["media", "fn"]
            model: [i18n("Media keys"), i18n("F1–F12, PrtSc, Ins, Del")]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.function_row_mode))
            onActivated: kcm.set("function_row_mode", values[currentIndex])
        }
    }

    FormCard.FormHeader {
        title: i18n("Media keys:")
        visible: kcm.settings.function_row === true && kcm.settings.function_row_mode === "media"
    }
    ColumnLayout {
        visible: kcm.settings.function_row === true && kcm.settings.function_row_mode === "media"
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing

        // Each row is {kind: key|cmd|url|app, value, icon}; the
        // setting serializes them comma-separated — key:NAME for
        // evdev keys (bare names still read as keys), cmd:/url:/app:
        // for the rest, and |icon-name for a chosen icon.
        ListModel { id: mediaModel }

        QtObject {
            id: mediaKeys
            readonly property int maxKeys: 15
            readonly property var commonKeys: [
                {key: "brightnessdown", label: i18n("Brightness down")},
                {key: "brightnessup", label: i18n("Brightness up")},
                {key: "kbdillumdown", label: i18n("Keyboard backlight down")},
                {key: "kbdillumup", label: i18n("Keyboard backlight up")},
                {key: "kbdillumtoggle", label: i18n("Keyboard backlight toggle")},
                {key: "mute", label: i18n("Mute")},
                {key: "volumedown", label: i18n("Volume down")},
                {key: "volumeup", label: i18n("Volume up")},
                {key: "micmute", label: i18n("Microphone mute")},
                {key: "playpause", label: i18n("Play / pause")},
                {key: "stopcd", label: i18n("Stop")},
                {key: "previoussong", label: i18n("Previous track")},
                {key: "nextsong", label: i18n("Next track")},
                {key: "homepage", label: i18n("Browser home")},
                {key: "www", label: i18n("Browser")},
                {key: "search", label: i18n("Search")},
                {key: "mail", label: i18n("Mail")},
                {key: "filemanager", label: i18n("File manager")},
                {key: "calc", label: i18n("Calculator")},
                {key: "camera", label: i18n("Camera")},
                {key: "rfkill", label: i18n("Airplane mode")},
                {key: "bluetooth", label: i18n("Bluetooth")},
                {key: "displayoff", label: i18n("Display off")},
                {key: "sleep", label: i18n("Sleep")},
                {key: "wakeup", label: i18n("Wake")},
                {key: "power", label: i18n("Power")},
                {key: "screenlock", label: i18n("Lock screen")},
                {key: "sysrq", label: i18n("Print screen")},
                {key: "insert", label: i18n("Insert")},
                {key: "delete", label: i18n("Delete")},
                {key: "f1", label: "F1"}, {key: "f2", label: "F2"}, {key: "f3", label: "F3"},
                {key: "f4", label: "F4"}, {key: "f5", label: "F5"}, {key: "f6", label: "F6"},
                {key: "f7", label: "F7"}, {key: "f8", label: "F8"}, {key: "f9", label: "F9"},
                {key: "f10", label: "F10"}, {key: "f11", label: "F11"}, {key: "f12", label: "F12"}
            ]
            // The icon a bare key wears, mirroring the keyboard's own
            // table — only for display; the keyboard resolves its own.
            readonly property var keyIcons: ({
                "mute": "audio-volume-muted", "volumedown": "audio-volume-low", "volumeup": "audio-volume-high",
                "micmute": "microphone-sensitivity-muted",
                "playpause": "media-playback-start", "stopcd": "media-playback-stop",
                "previoussong": "media-skip-backward", "nextsong": "media-skip-forward",
                "homepage": "go-home", "www": "internet-web-browser", "search": "system-search",
                "mail": "internet-mail", "filemanager": "system-file-manager", "calc": "accessories-calculator",
                "camera": "camera-photo", "rfkill": "airplane-mode", "bluetooth": "bluetooth-active",
                "displayoff": "video-display", "sleep": "system-suspend", "power": "system-shutdown",
                "screenlock": "system-lock-screen", "brightnessdown": "display-brightness-symbolic",
                "brightnessup": "display-brightness-symbolic", "kbdillumdown": "input-keyboard",
                "kbdillumup": "input-keyboard", "kbdillumtoggle": "input-keyboard",
                "sysrq": "spectacle", "insert": "insert-text", "delete": "edit-delete"
            })
            readonly property var presetIcons: [
                "system-run", "utilities-terminal", "applications-internet", "folder",
                "document-open", "emblem-favorite", "starred", "configure",
                "input-keyboard", "applications-multimedia", "mail-client", "spectacle",
                "edit-find", "go-home", "system-lock-screen", "system-shutdown",
                "media-playback-start", "audio-volume-high", "view-refresh", "window"
            ]
            function keyLabel(name) {
                for (const e of commonKeys) if (e.key === name) return e.label
                return name
            }
            function title(kind, value) {
                if (kind === "key") return keyLabel(value)
                if (kind === "app") {
                    for (const a of keyDialog.apps) if (a.id === value) return a.name
                }
                return value
            }
            function iconName(kind, value, icon) {
                if (icon) return icon
                if (kind === "key") return keyIcons[value] || "input-keyboard"
                if (kind === "cmd") return "utilities-terminal"
                if (kind === "url") return "applications-internet"
                for (const a of keyDialog.apps) if (a.id === value) return a.icon || "application-x-executable"
                return "application-x-executable"
            }
            function parseEntry(entry) {
                let icon = ""
                const pipe = entry.lastIndexOf("|")
                if (pipe >= 0) {
                    const tail = entry.slice(pipe + 1).trim()
                    if (tail && !tail.includes(" ")) {
                        icon = tail
                        entry = entry.slice(0, pipe).trim()
                    }
                }
                let kind = "key", value = entry
                const colon = entry.indexOf(":")
                if (colon > 0) {
                    const prefix = entry.slice(0, colon).trim().toLowerCase()
                    if (["key", "k"].includes(prefix)) { kind = "key"; value = entry.slice(colon + 1).trim() }
                    else if (["cmd", "command", "sh", "shell"].includes(prefix)) { kind = "cmd"; value = entry.slice(colon + 1).trim() }
                    else if (["url", "open", "link"].includes(prefix)) { kind = "url"; value = entry.slice(colon + 1).trim() }
                    else if (["app", "launch"].includes(prefix)) { kind = "app"; value = entry.slice(colon + 1).trim() }
                }
                return {kind: kind, value: value, iconName: icon}
            }
            function parse(text) {
                let entries = []
                for (const part of text.split(",")) {
                    const trimmed = part.trim()
                    if (!trimmed) continue
                    const first = trimmed.split(/\s+/)[0]
                    const typed = first.includes(":") && /^(key|k|cmd|command|sh|shell|url|open|link|app|launch)$/i.test(first.split(":")[0])
                    if (typed) entries.push(parseEntry(trimmed))
                    else for (const word of trimmed.split(/\s+/)) entries.push(parseEntry(word))
                }
                return entries
            }
            function serialize(kind, value, icon) {
                let body = kind === "key" ? (icon ? "key:" + value : value) : kind + ":" + value
                return icon ? body + "|" + icon : body
            }
            function commit() {
                let parts = []
                for (let i = 0; i < mediaModel.count; i++) {
                    const e = mediaModel.get(i)
                    parts.push(serialize(e.kind, e.value, e.iconName))
                }
                kcm.set("function_row_keys", parts.join(", "))
            }
            function reload() {
                const text = kcm.settings.function_row_keys || ""
                let parts = []
                for (let i = 0; i < mediaModel.count; i++) {
                    const e = mediaModel.get(i)
                    parts.push(serialize(e.kind, e.value, e.iconName))
                }
                if (parts.join(", ") === text.trim()) return
                mediaModel.clear()
                for (const e of parse(text).slice(0, maxKeys)) mediaModel.append(e)
            }
        }

        Connections {
            target: kcm
            function onSettingsChanged() { mediaKeys.reload() }
        }
        Component.onCompleted: mediaKeys.reload()

        FormCard.FormCard {
            Layout.fillWidth: true
            Controls.Frame {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                implicitHeight: Math.min(mediaList.contentHeight + topPadding + bottomPadding,
                                         Kirigami.Units.gridUnit * 11)
                ListView {
                    id: mediaList
                    anchors.fill: parent
                    clip: true
                    model: mediaModel
                    boundsBehavior: Flickable.StopAtBounds
                    delegate: Controls.ItemDelegate {
                        id: delegateRoot
                        required property int index
                        required property string kind
                        required property string value
                        required property string iconName
                        width: ListView.view.width
                        contentItem: RowLayout {
                            spacing: Kirigami.Units.smallSpacing
                            Kirigami.ListItemDragHandle {
                                listItem: delegateRoot
                                listView: mediaList
                                onMoveRequested: (from, to) => {
                                    mediaModel.move(from, to, 1)
                                    mediaKeys.commit()
                                }
                            }
                            Kirigami.Icon {
                                source: mediaKeys.iconName(delegateRoot.kind, delegateRoot.value, delegateRoot.iconName)
                                implicitWidth: Kirigami.Units.iconSizes.smallMedium
                                implicitHeight: Kirigami.Units.iconSizes.smallMedium
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 0
                                Controls.Label {
                                    Layout.fillWidth: true
                                    elide: Text.ElideRight
                                    text: mediaKeys.title(delegateRoot.kind, delegateRoot.value)
                                }
                                Controls.Label {
                                    Layout.fillWidth: true
                                    visible: delegateRoot.kind !== "key"
                                    elide: Text.ElideRight
                                    opacity: 0.6
                                    font: Kirigami.Theme.smallFont
                                    text: ({ key: "", cmd: i18n("Command"), url: i18n("URL"), app: delegateRoot.value })[delegateRoot.kind]
                                }
                            }
                            Controls.ToolButton {
                                icon.name: "entry-edit"
                                display: Controls.AbstractButton.IconOnly
                                Controls.ToolTip.text: i18n("Edit key")
                                onClicked: keyDialog.openFor(delegateRoot.index)
                            }
                            Controls.ToolButton {
                                icon.name: "list-remove"
                                display: Controls.AbstractButton.IconOnly
                                Controls.ToolTip.text: i18n("Remove key")
                                onClicked: {
                                    mediaModel.remove(delegateRoot.index)
                                    mediaKeys.commit()
                                }
                            }
                        }
                    }
                }
            }
            RowLayout {
                spacing: Kirigami.Units.smallSpacing
                Layout.leftMargin: Kirigami.Units.largeSpacing
                Layout.rightMargin: Kirigami.Units.largeSpacing
                Controls.Button {
                    text: i18n("Add key…")
                    icon.name: "list-add"
                    enabled: mediaModel.count < mediaKeys.maxKeys
                    onClicked: keyDialog.openFor(-1)
                }
                Controls.Button {
                    text: i18n("Reset to defaults")
                    onClicked: kcm.set("function_row_keys",
                        "brightnessdown brightnessup kbdillumtoggle previoussong playpause nextsong " +
                        "mute volumedown volumeup sysrq insert delete rfkill sleep search")
                }
                Controls.Label {
                    text: i18np("%1 of %2 keys", "%1 of %2 keys", mediaModel.count, mediaKeys.maxKeys)
                    opacity: 0.7
                }
            }
            Controls.Label {
                wrapMode: Text.WordWrap
                Layout.maximumWidth: Kirigami.Units.gridUnit * 24
                Layout.leftMargin: Kirigami.Units.largeSpacing
                Layout.bottomMargin: Kirigami.Units.largeSpacing
                text: i18n("Keys do what their name says — commands run through the shell, URLs open in the browser, apps launch by name.")
            }
        }
    }

    FormCard.FormHeader {
        title: i18n("Keys")
    }
    FormCard.FormCard {
        Layout.fillWidth: true

        FormCard.FormCheckDelegate {
            text: i18n("Symbols pane (?123)")
            checked: kcm.settings.symbols_enabled === true
            onToggled: kcm.set("symbols_enabled", checked)
        }
        FormCard.FormComboBoxDelegate {
            text: i18n("Preset:")
            visible: kcm.settings.symbols_enabled === true
            property list<string> values: ["default", "programming", "cmd"]
            model: [i18n("Default"), i18n("Programming"), i18n("Command line")]
            currentIndex: Math.max(0, values.indexOf(kcm.settings.symbols_preset))
            onActivated: kcm.set("symbols_preset", values[currentIndex])
        }
        FormCard.FormCheckDelegate {
            text: i18n("Show the pressed key above it (key preview)")
            checked: kcm.settings.key_preview === true
            onToggled: kcm.set("key_preview", checked)
        }
    }
    }

    Kirigami.Dialog {
        id: keyDialog
        title: editIndex < 0 ? i18n("Add Key") : i18n("Edit Key")
        standardButtons: Kirigami.Dialog.Ok | Kirigami.Dialog.Cancel
        padding: Kirigami.Units.largeSpacing
        preferredWidth: Kirigami.Units.gridUnit * 26

        // editIndex: the model row being edited, or -1 for Add. The
        // entry builds on accept as kind:value|icon.
        property int editIndex: -1
        property string kind: "key"
        property string keyName: ""
        property string textValue: ""
        property string appId: ""
        property string iconName: ""
        // [{id, name, icon}] from kcm.appList(), loaded once on demand.
        property var apps: []
        property var filteredApps: []

        function openFor(index) {
            if (apps.length === 0) {
                apps = kcm.appList()
                filteredApps = apps
            }
            editIndex = index
            if (index >= 0) {
                const e = mediaModel.get(index)
                kind = e.kind
                keyName = e.kind === "key" ? e.value : ""
                textValue = e.kind === "cmd" || e.kind === "url" ? e.value : ""
                appId = e.kind === "app" ? e.value : ""
                iconName = e.iconName
            } else {
                kind = "key"
                keyName = ""
                textValue = ""
                appId = ""
                iconName = ""
            }
            appSearch.text = ""
            keyCombo.editText = keyName ? mediaKeys.keyLabel(keyName) : ""
            open()
        }
        function value() {
            if (kind === "key") return keyName.trim()
            if (kind === "app") return appId
            return textValue.trim()
        }
        onAccepted: {
            const v = value()
            if (!v) return
            const entry = {kind: kind, value: v, iconName: iconName.trim()}
            if (editIndex >= 0) mediaModel.set(editIndex, entry)
            else mediaModel.append(entry)
            mediaKeys.commit()
        }

        contentItem: Kirigami.FormLayout {
            wideMode: true
            RowLayout {
                Kirigami.FormData.label: i18n("Type:")
                Controls.ComboBox {
                    property list<string> values: ["key", "cmd", "url", "app"]
                    model: [i18n("Key"), i18n("Command"), i18n("URL"), i18n("App")]
                    currentIndex: values.indexOf(keyDialog.kind)
                    onActivated: keyDialog.kind = values[currentIndex]
                    Layout.fillWidth: true
                }
            }
            Controls.ComboBox {
                id: keyCombo
                visible: keyDialog.kind === "key"
                Kirigami.FormData.label: i18n("Key:")
                editable: true
                Layout.fillWidth: true
                model: mediaKeys.commonKeys
                textRole: "label"
                onEditTextChanged: {
                    // A known label maps to its key name; anything else is
                    // a raw evdev name the user typed.
                    for (const e of mediaKeys.commonKeys) {
                        if (e.label === editText) { keyDialog.keyName = e.key; return }
                    }
                    keyDialog.keyName = editText.trim().toLowerCase()
                }
                onActivated: (index) => { keyDialog.keyName = mediaKeys.commonKeys[index].key }
            }
            Controls.TextField {
                visible: keyDialog.kind === "cmd"
                Kirigami.FormData.label: i18n("Command:")
                Layout.fillWidth: true
                text: keyDialog.textValue
                placeholderText: "notify-send 'hello'"
                onTextChanged: keyDialog.textValue = text
            }
            Controls.TextField {
                visible: keyDialog.kind === "url"
                Kirigami.FormData.label: i18n("Address:")
                Layout.fillWidth: true
                text: keyDialog.textValue
                placeholderText: "https://…"
                onTextChanged: keyDialog.textValue = text
            }
            ColumnLayout {
                visible: keyDialog.kind === "app"
                Kirigami.FormData.label: i18n("Application:")
                Layout.fillWidth: true
                Kirigami.SearchField {
                    id: appSearch
                    Layout.fillWidth: true
                    placeholderText: i18n("Search applications…")
                    onTextChanged: {
                        const q = text.trim().toLowerCase()
                        keyDialog.filteredApps = q ? keyDialog.apps.filter(a => a.name.toLowerCase().includes(q) || a.id.toLowerCase().includes(q)) : keyDialog.apps
                    }
                }
                ListView {
                    id: appListView
                    Layout.fillWidth: true
                    Layout.preferredHeight: Kirigami.Units.gridUnit * 10
                    clip: true
                    model: keyDialog.filteredApps
                    currentIndex: -1
                    delegate: Controls.ItemDelegate {
                        required property var modelData
                        width: ListView.view.width
                        highlighted: keyDialog.appId === modelData.id
                        contentItem: RowLayout {
                            spacing: Kirigami.Units.smallSpacing
                            Kirigami.Icon {
                                source: modelData.icon || "application-x-executable"
                                implicitWidth: Kirigami.Units.iconSizes.smallMedium
                                implicitHeight: Kirigami.Units.iconSizes.smallMedium
                            }
                            Controls.Label {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                text: modelData.name
                            }
                        }
                        onClicked: {
                            keyDialog.appId = modelData.id
                            // A picked app wears its own icon unless the
                            // user overrides it below.
                            if (!keyDialog.iconName) keyDialog.iconName = ""
                        }
                    }
                }
            }
            RowLayout {
                Kirigami.FormData.label: i18n("Icon:")
                spacing: Kirigami.Units.smallSpacing
                Kirigami.Icon {
                    source: keyDialog.iconName || mediaKeys.iconName(keyDialog.kind, keyDialog.value(), "")
                    implicitWidth: Kirigami.Units.iconSizes.medium
                    implicitHeight: Kirigami.Units.iconSizes.medium
                }
                Controls.TextField {
                    Layout.fillWidth: true
                    text: keyDialog.iconName
                    placeholderText: keyDialog.kind === "app" ? i18n("the app's own icon") : i18n("icon name (optional)")
                    onTextChanged: keyDialog.iconName = text
                }
                Controls.ToolButton {
                    icon.name: "edit-clear"
                    display: Controls.AbstractButton.IconOnly
                    visible: keyDialog.iconName.length > 0
                    Controls.ToolTip.text: i18n("Use the default icon")
                    onClicked: keyDialog.iconName = ""
                }
            }
            Flow {
                Kirigami.FormData.label: i18n("Common icons:")
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                Repeater {
                    model: mediaKeys.presetIcons
                    Controls.ToolButton {
                        required property string modelData
                        icon.name: modelData
                        display: Controls.AbstractButton.IconOnly
                        checkable: true
                        checked: keyDialog.iconName === modelData
                        onClicked: keyDialog.iconName = checked ? modelData : ""
                    }
                }
            }
        }
    }


}
