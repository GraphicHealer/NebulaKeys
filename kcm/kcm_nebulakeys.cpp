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

#include <QDir>
#include <QFile>
#include <QProcess>
#include <QFileInfo>
#include <QSaveFile>
#include <QStandardPaths>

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
        {QStringLiteral("auto_show"), false},
        {QStringLiteral("auto_show_tablet_only"), true},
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
            const QString key = line.left(eq).trimmed();
            const QString value = line.mid(eq + 1).trimmed();
            if (m_settings.contains(key)) {
                if (m_settings[key].typeId() == QMetaType::Bool) {
                    m_settings[key] = (value == QStringLiteral("true"));
                } else if (m_settings[key].typeId() == QMetaType::Double) {
                    m_settings[key] = value.toDouble();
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
