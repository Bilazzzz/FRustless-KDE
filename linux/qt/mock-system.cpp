// Private D-Bus fixture, never installed. No dependency on PyGObject or a GNOME session.
#include <QtCore>
#include <QtDBus>

namespace {
const QString login = "/org/freedesktop/login1/session/_1";
const QString tty = "/org/freedesktop/login1/session/_2";
const QString props = "org.freedesktop.DBus.Properties";
struct Property {
    QString path, interface, name;
    bool on = false;
    QVariant value() const {
        if (name == "ActiveProfile")
            return on ? QString("power-saver") : QString("balanced");
        return on;
    }
};
class Services final : public QDBusVirtualObject {
    QMap<QString, Property> states = {
        {"battery", {"/org/freedesktop/UPower", "org.freedesktop.UPower", "OnBattery"}},
        {"locked", {login, "org.freedesktop.login1.Session", "LockedHint"}},
        {"saver",
         {"/org/freedesktop/UPower/PowerProfiles", "org.freedesktop.UPower.PowerProfiles",
          "ActiveProfile"}}};

  public:
    QString introspect(const QString &path) const override {
        if (path == "/mock")
            return R"(<interface name="local.FRustlessKDEMockSystem"><method name="Set"><arg type="s" direction="in"/><arg type="b" direction="in"/></method></interface>)";
        return {};
    }
    bool handleMessage(const QDBusMessage &m, const QDBusConnection &conn) override {
        const auto args = m.arguments();
        if (m.member() == "GetSession")
            return conn.send(m.createReply(
                QVariant::fromValue(QDBusObjectPath(args.value(0).toString() == "tty" ? tty : login))));
        if (m.path() == "/mock" && m.member() == "Set" && states.contains(args.value(0).toString())) {
            auto &p = states[args[0].toString()];
            p.on = args.value(1).toBool();
            auto changed = QDBusMessage::createSignal(p.path, props, "PropertiesChanged");
            changed << p.interface << QVariantMap{{p.name, p.value()}} << QStringList{};
            conn.send(changed);
            return conn.send(m.createReply());
        }
        if (m.interface() != props || m.member() != "Get")
            return false;
        const auto key = args.value(1).toString();
        if (key == "OnBattery" && qEnvironmentVariableIntValue("FRAME_MOCK_STUCK"))
            return true;
        QVariant v;
        if (key == "Display")
            v = QVariant::fromValue(std::make_pair(QString("1"), QDBusObjectPath(login)));
        if (key == "Type")
            v = m.path() == tty ? "tty" : "wayland";
        if (key == "LockedHint" && m.path() == tty)
            v = false;
        for (const auto &p : std::as_const(states))
            if (p.name == key && p.path == m.path())
                v = p.value();
        return v.isValid() && conn.send(m.createReply(QVariant::fromValue(QDBusVariant(v))));
    }
};
} // namespace
int main(int argc, char **argv) {
    const auto address = qgetenv("DBUS_SYSTEM_BUS_ADDRESS");
    const auto runtime = qgetenv("XDG_RUNTIME_DIR");
    if (!(address.startsWith("unix:path=/tmp/dbus-") || address.startsWith("unix:abstract=") ||
          (!runtime.isEmpty() && address == "unix:path=" + runtime + "/system-bus")))
        return 2;
    QCoreApplication app(argc, argv);
    qDBusRegisterMetaType<std::pair<QString, QDBusObjectPath>>();
    auto bus = QDBusConnection::systemBus();
    Services mock;
    if (!bus.registerVirtualObject("/", &mock, QDBusConnection::SubPath))
        return 1;
    for (const auto *name : {"org.freedesktop.login1", "org.freedesktop.UPower",
                             "org.freedesktop.UPower.PowerProfiles", "local.FRustlessKDEMockSystem"})
        if (!bus.registerService(name))
            return 1;
    return app.exec();
}
