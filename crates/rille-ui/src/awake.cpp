// Asks the desktop to keep the screen on (no blanking, dimming or lock) over
// org.freedesktop.ScreenSaver, which GNOME, KDE and others provide. Used on
// the UI thread only; the calls never wait for the desktop.
#include <QtCore/QCoreApplication>
#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusPendingCallWatcher>
#include <QtDBus/QDBusPendingReply>

namespace {

bool wanted = false;
bool asking = false;
bool held = false;
uint cookie = 0;

QDBusMessage call(const char *method)
{
    return QDBusMessage::createMethodCall(QStringLiteral("org.freedesktop.ScreenSaver"),
                                          QStringLiteral("/org/freedesktop/ScreenSaver"),
                                          QStringLiteral("org.freedesktop.ScreenSaver"),
                                          QString::fromLatin1(method));
}

void release()
{
    held = false;
    auto m = call("UnInhibit");
    m << cookie;
    QDBusConnection::sessionBus().send(m);
}

} // namespace

// The desktop drops the request by itself when rille quits.
extern "C" void rille_keep_screen_on(bool on)
{
    wanted = on;
    if (!on && held) {
        release();
    } else if (on && !held && !asking) {
        asking = true;
        auto m = call("Inhibit");
        m << QStringLiteral("rille") << QStringLiteral("Playing music");
        auto *watcher =
            new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(m), QCoreApplication::instance());
        QObject::connect(watcher, &QDBusPendingCallWatcher::finished, watcher, [](QDBusPendingCallWatcher *w) {
            const QDBusPendingReply<uint> reply = *w;
            asking = false;
            if (reply.isValid()) {
                held = true;
                cookie = reply.value();
                // Stopped while the desktop was answering.
                if (!wanted)
                    release();
            }
            w->deleteLater();
        });
    }
}
