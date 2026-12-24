/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */
#include "kcm_nebulakeys.h"

#include <KConfigGroup>
#include <KPluginFactory>
#include <KLocalizedString>
#include <KSharedConfig>

#include <QDBusInterface>
#include <QDir>
#include <QFile>
#include <QProcess>
#include <QFileInfo>
#include <QSaveFile>
#include <QSet>
#include <QStandardPaths>

#include <sys/stat.h>
#include <sys/sysmacros.h>

K_PLUGIN_CLASS_WITH_JSON(NebulaKeysModule, "kcm_nebulakeys.json")

namespace
{
QString xdgConfig()
{
    const QString base = qEnvironmentVariable("XDG_CONFIG_HOME");
    return base.startsWith(QLatin1Char('/')) ? base : QDir::homePath() + QStringLiteral("/.config");
}

// The same defaults the keyboard itself uses.
QVariantMap defaultSettings()
{
    return {
        {QStringLiteral("theme"), QStringLiteral("dark")},
        {QStringLiteral("opacity"), 0.88},
        {QStringLiteral("suggestions"), true},
        {QStringLiteral("learning"), true},
        {QStringLiteral("function_row"), false},
        {QStringLiteral("function_row_mode"), QStringLiteral("media")},
        {QStringLiteral("function_row_keys"),
         QStringLiteral("brightnessdown brightnessup kbdillumtoggle previoussong playpause nextsong "
                        "mute volumedown volumeup sysrq insert delete rfkill sleep search")},
        {QStringLiteral("adaptive_layouts"), true},
        {QStringLiteral("split"), false},
        {QStringLiteral("mode"), QStringLiteral("floating")},
        {QStringLiteral("dock_layout"), QStringLiteral("centered")},
        {QStringLiteral("auto_show"), false},
        {QStringLiteral("auto_show_tablet_only"), true},
        {QStringLiteral("modifier_tap"), QStringLiteral("toggle")},
        {QStringLiteral("tap_modifiers"), QStringLiteral("shift ctrl alt")},
        {QStringLiteral("caps_double_tap_ms"), 300},
        {QStringLiteral("swipe_deadzone"), 12},
        {QStringLiteral("backspace_swipe_distance"), 48},
        {QStringLiteral("spacebar_accel"), true},
        {QStringLiteral("spacebar_accel_level"), 3},
        {QStringLiteral("hold_alternates"), false},
        {QStringLiteral("symbol_hints"), false},
        {QStringLiteral("symbols_enabled"), true},
        {QStringLiteral("key_preview"), true},
        {QStringLiteral("arrow_nav"), true},
        {QStringLiteral("symbols_preset"), QStringLiteral("default")},
        {QStringLiteral("auto_caps"), true},
        {QStringLiteral("double_space_period"), true},
        {QStringLiteral("punct_hold"), true},
        {QStringLiteral("altcodes"), true},
        {QStringLiteral("spacebar_cursor"), true},
        {QStringLiteral("key_repeat_delay"), 400},
        {QStringLiteral("key_repeat_interval"), 100},
        {QStringLiteral("backspace_swipe"), true},
        {QStringLiteral("key_sound"), false},
        {QStringLiteral("key_sound_volume"), 50},
        {QStringLiteral("key_vibrate"), false},
        {QStringLiteral("key_vibrate_ms"), 20},
    };
}

// NebulaKeys installs where install.sh put it; find it there or on PATH.
QString binPath()
{
    const QString local = QDir::homePath() + QStringLiteral("/.local/bin/nebulakeys");
    for (const QString &path : {local,
                                QStringLiteral("/usr/local/bin/nebulakeys"),
                                QStringLiteral("/usr/bin/nebulakeys")}) {
        if (QFile::exists(path)) {
            return path;
        }
    }
    const QString onPath = QStandardPaths::findExecutable(QStringLiteral("nebulakeys"));
    return onPath.isEmpty() ? QStringLiteral("nebulakeys") : onPath;
}

// A bit in a sysfs capability bitmap: the file prints 64-bit words most-
// significant first, so bit N is bit N%64 of the N/64-th word from the end.
bool hasBit(const QByteArray &bitmap, int bit)
{
    const QByteArrayList words = bitmap.trimmed().split(' ');
    const int word = bit / 64;
    if (words.size() <= word) {
        return false;
    }
    bool ok = false;
    const qulonglong bits = words.at(words.size() - 1 - word).toULongLong(&ok, 16);
    return ok && (bits & (1ULL << (bit % 64)));
}

// The same probe the keyboard makes, via sysfs so no device permissions
// are needed: FF_RUMBLE (0x50) in any event node's ff bitmap.
bool hasForceFeedback()
{
    const QDir input(QStringLiteral("/sys/class/input"));
    const QStringList events = input.entryList(QStringList() << QStringLiteral("event*"), QDir::Dirs);
    for (const QString &event : events) {
        QFile file(input.filePath(event + QStringLiteral("/device/capabilities/ff")));
        if (file.open(QIODevice::ReadOnly) && hasBit(file.readAll(), 0x50)) {
            return true;
        }
    }
    return false;
}

// feedbackd registers org.sigxcpu.Feedback; its service file existing
// means D-Bus can activate it, running or not.
bool hasFeedbackd()
{
    for (const QString &dir : QStandardPaths::standardLocations(QStandardPaths::GenericDataLocation)) {
        if (QFile::exists(dir + QStringLiteral("/dbus-1/services/org.sigxcpu.Feedback.service"))) {
            return true;
        }
    }
    return false;
}

// A touchscreen or digitizer pen device. udev tags them
// (ID_INPUT_TOUCHSCREEN / ID_INPUT_TABLET) better than evdev bits can —
// a touchpad advertises BTN_TOUCH too — so read udev's data files by the
// event node's device numbers.
bool hasTouchInput()
{
    const QDir dev(QStringLiteral("/dev/input"));
    const QStringList events = dev.entryList(QStringList() << QStringLiteral("event*"), QDir::Files);
    for (const QString &event : events) {
        struct stat st;
        if (::stat(dev.filePath(event).toLocal8Bit().constData(), &st) != 0 || !S_ISCHR(st.st_mode)) {
            continue;
        }
        QFile data(QStringLiteral("/run/udev/data/c%1:%2").arg(major(st.st_rdev)).arg(minor(st.st_rdev)));
        if (!data.open(QIODevice::ReadOnly)) {
            continue;
        }
        const QByteArray udev = data.readAll();
        if (udev.contains("ID_INPUT_TOUCHSCREEN=1") || udev.contains("ID_INPUT_TABLET=1")) {
            return true;
        }
    }
    return false;
}

// A device with a tablet-mode switch (SW_TABLET_MODE, bit 1 in the sw
// bitmap) — e.g. the Surface DTX. KWin's tabletModeAvailable property
// misses these: its manager only sets it when a switch hotplugs after
// KWin starts, so check the devices ourselves.
bool hasTabletModeSwitch()
{
    const QDir input(QStringLiteral("/sys/class/input"));
    const QStringList events = input.entryList(QStringList() << QStringLiteral("event*"), QDir::Dirs);
    for (const QString &event : events) {
        QFile file(input.filePath(event + QStringLiteral("/device/capabilities/sw")));
        if (file.open(QIODevice::ReadOnly) && hasBit(file.readAll(), 1)) {
            return true;
        }
    }
    return false;
}
}

NebulaKeysModule::NebulaKeysModule(QObject *parent, const KPluginMetaData &data)
    : KQuickConfigModule(parent, data)
{
    setButtons(Apply | Default);

    QProcess probe;
    probe.start(binPath(), {QStringLiteral("--version")});
    if (probe.waitForFinished(3000)) {
        // "nebulakeys 0.5.8"
        m_version = QString::fromUtf8(probe.readAllStandardOutput()).trimmed().section(QLatin1Char(' '), -1);
    }
    if (m_version.isEmpty()) {
        m_version = i18n("not installed");
    }

    load();
}

QString NebulaKeysModule::configPath() const
{
    return xdgConfig() + QStringLiteral("/nebulakeys/config");
}

bool NebulaKeysModule::vibrateAvailable() const
{
    return hasForceFeedback() || hasFeedbackd();
}

bool NebulaKeysModule::soundAvailable() const
{
    for (const QString &name : {QStringLiteral("pw-play"), QStringLiteral("paplay"), QStringLiteral("aplay")}) {
        if (!QStandardPaths::findExecutable(name).isEmpty()) {
            return true;
        }
    }
    return false;
}

bool NebulaKeysModule::tabletModeAvailable() const
{
    // A real switch device answers it, and so does KWin's property — which
    // also covers the no-switch case (touchscreen present, no pointer).
    if (hasTabletModeSwitch()) {
        return true;
    }
    const QDBusInterface kwin(QStringLiteral("org.kde.KWin"),
                              QStringLiteral("/org/kde/KWin"),
                              QStringLiteral("org.kde.KWin.TabletModeManager"),
                              QDBusConnection::sessionBus());
    return kwin.isValid() && kwin.property("tabletModeAvailable").toBool();
}

bool NebulaKeysModule::touchAvailable() const
{
    return hasTouchInput();
}

QString NebulaKeysModule::version() const
{
    return m_version;
}

QVariantMap NebulaKeysModule::settings() const
{
    return m_settings;
}

bool NebulaKeysModule::running() const
{
    const QString socket = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation) + QStringLiteral("/nebulakeys.sock");
    return QFile::exists(socket);
}

bool NebulaKeysModule::inputMethod() const
{
    const auto wayland = KSharedConfig::openConfig(QStringLiteral("kwinrc"))->group(QStringLiteral("Wayland"));
    return wayland.readEntry(QStringLiteral("InputMethod"), QString()).endsWith(QStringLiteral("/nebulakeys.desktop"));
}

void NebulaKeysModule::load()
{
    m_settings = defaultSettings();
    m_extra.clear();

    QFile file(configPath());
    if (file.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!file.atEnd()) {
            const QString line = QString::fromUtf8(file.readLine()).trimmed();
            const int eq = line.indexOf(QLatin1Char('='));
            if (line.startsWith(QLatin1Char('#')) || eq <= 0) {
                continue;
            }
            QString key = line.left(eq).trimmed();
            const QString value = line.mid(eq + 1).trimmed();
            // Renamed keys still read their old name.
            if (key == QLatin1String("hold_for_symbols")) {
                key = QStringLiteral("hold_alternates");
            }
            if (m_settings.contains(key)) {
                if (m_settings[key].typeId() == QMetaType::Bool) {
                    m_settings[key] = (value == QStringLiteral("true"));
                } else if (m_settings[key].typeId() == QMetaType::Double) {
                    m_settings[key] = value.toDouble();
                } else if (m_settings[key].typeId() == QMetaType::Int) {
                    m_settings[key] = value.toInt();
                } else {
                    m_settings[key] = value;
                }
            } else {
                m_extra[key] = value;
            }
        }
    }
    Q_EMIT settingsChanged();
}

void NebulaKeysModule::save()
{
    QDir().mkpath(QFileInfo(configPath()).absolutePath());
    QSaveFile file(configPath());
    if (!file.open(QIODevice::WriteOnly | QIODevice::Text)) {
        return;
    }
    for (auto it = m_extra.cbegin(); it != m_extra.cend(); ++it) {
        file.write(it.key().toUtf8() + " = " + it.value().toString().toUtf8() + "\n");
    }
    for (auto it = m_settings.cbegin(); it != m_settings.cend(); ++it) {
        const QVariant value = it.value();
        file.write(it.key().toUtf8() + " = " +
                   (value.typeId() == QMetaType::Bool ? (value.toBool() ? "true" : "false") : value.toString().toUtf8()) + "\n");
    }
    if (!file.commit()) {
        return;
    }
    sendCommand(QStringLiteral("--reload"));
}

void NebulaKeysModule::defaults()
{
    m_settings = defaultSettings();
    setNeedsSave(true);
    Q_EMIT settingsChanged();
}

void NebulaKeysModule::set(const QString &key, const QVariant &value)
{
    if (!m_settings.contains(key) || m_settings[key] == value) {
        return;
    }
    m_settings[key] = value;
    setNeedsSave(true);
    Q_EMIT settingsChanged();
}

QVariantList NebulaKeysModule::appList() const
{
    // .desktop files under every XDG applications dir, first dir winning
    // on a duplicate id — the same precedence menus use.
    QVariantList out;
    QSet<QString> seen;
    for (const QString &dir : QStandardPaths::standardLocations(QStandardPaths::ApplicationsLocation)) {
        const QDir d(dir);
        for (const QFileInfo &file : d.entryInfoList({QStringLiteral("*.desktop")}, QDir::Files, QDir::Name)) {
            const QString id = file.completeBaseName();
            if (seen.contains(id)) {
                continue;
            }
            QFile f(file.absoluteFilePath());
            if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) {
                continue;
            }
            QString name, icon;
            bool skip = false;
            bool inEntry = false;
            while (!f.atEnd()) {
                const QString line = QString::fromUtf8(f.readLine()).trimmed();
                if (line.startsWith(QLatin1Char('['))) {
                    inEntry = line == QLatin1String("[Desktop Entry]");
                    continue;
                }
                if (!inEntry) {
                    continue;
                }
                if (line.startsWith(QLatin1String("Name="))) {
                    name = line.mid(5);
                } else if (line.startsWith(QLatin1String("Icon="))) {
                    icon = line.mid(5);
                } else if (line == QLatin1String("NoDisplay=true") || line == QLatin1String("Hidden=true")) {
                    skip = true;
                    break;
                }
            }
            if (!skip && !name.isEmpty()) {
                seen.insert(id);
                out.append(QVariantMap{{QStringLiteral("id"), id}, {QStringLiteral("name"), name}, {QStringLiteral("icon"), icon}});
            }
        }
    }
    return out;
}

QString NebulaKeysModule::loginScreen() const
{
    QProcess probe;
    probe.start(binPath(), {QStringLiteral("--login-screen-status")});
    if (probe.waitForFinished(3000)) {
        const QString out = QString::fromUtf8(probe.readAllStandardOutput()).trimmed();
        if (!out.isEmpty()) {
            return out;
        }
    }
    return QStringLiteral("unsupported");
}

void NebulaKeysModule::setLoginScreen(bool on)
{
    static const QString helper = [] {
        for (const QString &path : {QStringLiteral("/usr/libexec/nebulakeys-login-screen"),
                                    QStringLiteral("/usr/local/libexec/nebulakeys-login-screen")}) {
            if (QFile::exists(path)) {
                return path;
            }
        }
        return QString();
    }();
    if (helper.isEmpty()) {
        return;
    }
    auto *process = new QProcess(this);
    connect(process,
            qOverload<int, QProcess::ExitStatus>(&QProcess::finished),
            process,
            [this, process](int, QProcess::ExitStatus) {
                Q_EMIT loginScreenChanged();
                process->deleteLater();
            });
    process->start(QStringLiteral("pkexec"), {helper, on ? QStringLiteral("on") : QStringLiteral("off")});
}

void NebulaKeysModule::sendCommand(const QString &command)
{
    const QString bin = binPath();
    if (QFile::exists(bin)) {
        QProcess::startDetached(bin, {command});
    }
}

void NebulaKeysModule::forgetLearned()
{
    if (running()) {
        sendCommand(QStringLiteral("--forget"));
        return;
    }
    const QString base = qEnvironmentVariable("XDG_DATA_HOME").startsWith(QLatin1Char('/'))
        ? qEnvironmentVariable("XDG_DATA_HOME")
        : QDir::homePath() + QStringLiteral("/.local/share");
    QFile::remove(base + QStringLiteral("/nebulakeys/learned.txt"));
    QFile::remove(base + QStringLiteral("/nebulakeys/learned_next.txt"));
}

#include "kcm_nebulakeys.moc"
