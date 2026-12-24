/**
 * SPDX-FileCopyrightText: 2026 GraphicHealer
 *
 * SPDX-License-Identifier: MIT
 */
#pragma once

#include <KQuickConfigModule>
#include <QVariantMap>

// The System Settings page for NebulaKeys. It edits the same plain
// "key = value" config file the keyboard reads (~/.config/nebulakeys/config)
// and tells the running keyboard to reload it on save.
class NebulaKeysModule : public KQuickConfigModule
{
    Q_OBJECT
    Q_PROPERTY(QVariantMap settings READ settings NOTIFY settingsChanged)
    Q_PROPERTY(bool running READ running NOTIFY runningChanged)
    Q_PROPERTY(QString version READ version CONSTANT)
    Q_PROPERTY(bool inputMethod READ inputMethod CONSTANT)
    Q_PROPERTY(QString configPath READ configPath CONSTANT)
    // Whether vibration can work here: a force-feedback device or feedbackd.
    Q_PROPERTY(bool vibrateAvailable READ vibrateAvailable CONSTANT)
    // Whether a click can play: pw-play/paplay/aplay on PATH.
    Q_PROPERTY(bool soundAvailable READ soundAvailable CONSTANT)
    // Whether this machine can be in tablet mode (KWin).
    Q_PROPERTY(bool tabletModeAvailable READ tabletModeAvailable CONSTANT)
    // Whether a touchscreen or digitizer is present (udev).
    Q_PROPERTY(bool touchAvailable READ touchAvailable CONSTANT)
    // Login-screen state: "enabled", "disabled",
    // "needs-system-install", "unsupported" (no Plasma Login Manager).
    Q_PROPERTY(QString loginScreen READ loginScreen NOTIFY loginScreenChanged)

public:
    NebulaKeysModule(QObject *parent, const KPluginMetaData &data);

    QVariantMap settings() const;
    bool running() const;
    QString version() const;
    // Whether KWin's virtual keyboard slot points at us.
    bool inputMethod() const;
    QString configPath() const;
    bool vibrateAvailable() const;
    bool soundAvailable() const;
    bool tabletModeAvailable() const;
    bool touchAvailable() const;
    QString loginScreen() const;

    // Installed apps for the media-key editor's "app" type:
    // [{id, name, icon}] from the XDG applications dirs.
    Q_INVOKABLE QVariantList appList() const;
    // Stage a setting; it reaches the file on save().
    Q_INVOKABLE void set(const QString &key, const QVariant &value);
    // Clear the learned words and pairs.
    Q_INVOKABLE void forgetLearned();
    // --show / --hide / --quit the running keyboard.
    Q_INVOKABLE void sendCommand(const QString &command);
    // Switch the login-screen keyboard via the pkexec helper.
    Q_INVOKABLE void setLoginScreen(bool on);

    void load() override;
    void save() override;
    void defaults() override;

Q_SIGNALS:
    void settingsChanged();
    void runningChanged();
    void loginScreenChanged();

private:
    // Keys the file may hold that this page doesn't set: kept on save.
    QVariantMap m_extra;
    QVariantMap m_settings;
    QString m_version;
};
