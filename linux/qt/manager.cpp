// Qt Quick runs in its own process. No WebEngine, JS evaluation from IPC,
// direct disk access to projects or polling for library changes here.
#include "common.h"
#include "preferences.h"
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlNetworkAccessManagerFactory>
#include <QQuickWindow>
#include <QtNetwork>

#ifdef HAVE_KF6
#include <KFileCustomDialog>
#include <KFileFilter>
#include <KFileWidget>
#include <KWindowSystem>
#endif
namespace {
inline QString pick(QWidget *parent, const Object &msg) {
#ifndef HAVE_KF6
    QStringList filters;
    for (const auto &filter : msg["filters"].toArray())
        filters << filter.toString();
    const auto title = msg["dialog"].toString();
    return filters.isEmpty()
               ? QFileDialog::getExistingDirectory(parent, title)
               : QFileDialog::getOpenFileName(parent, title, QString(), filters.join(";;"));
#else
    KFileCustomDialog dialog(parent);
    dialog.setWindowTitle(msg["dialog"].toString());
    auto *files = dialog.fileWidget();
    files->setOperationMode(KFileWidget::Opening);
    QList<KFileFilter> filters;
    for (const auto &name : msg["filters"].toArray()) {
        const auto text = name.toString();
        filters.append(KFileFilter(text.section(" (", 0, 0),
                                   text.section(" (", -1).chopped(1).split(' ', Qt::SkipEmptyParts),
                                   {}));
    }
    files->setMode(KFile::LocalOnly | KFile::ExistingOnly |
                   (filters.isEmpty() ? KFile::Directory : KFile::File));
    if (!filters.isEmpty())
        files->setFilters(filters);
    return dialog.exec() == QDialog::Accepted ? files->selectedUrl().toLocalFile() : QString();
#endif
}

// Images (including animated previews) use the same allow-listed URLs as the
// old page. Qt Quick issues requests from a loader thread, so only use queued
// notifications between replies and the GUI-thread pipe reader.
class Preview final : public QNetworkReply {
    QByteArray bytes;
    qint64 offset = 0;

  public:
    explicit Preview(const QNetworkRequest &request, QObject *parent) : QNetworkReply(parent) {
        setRequest(request);
        setUrl(request.url());
        setOperation(QNetworkAccessManager::GetOperation);
        open(QIODevice::ReadOnly | QIODevice::Unbuffered);
    }
    void abort() override { complete({}, {}, false); }
    qint64 bytesAvailable() const override {
        return bytes.size() - offset + QNetworkReply::bytesAvailable();
    }
    qint64 readData(char *data, qint64 size) override {
        const auto n = qMin(size, bytes.size() - offset);
        if (n <= 0)
            return isFinished() ? -1 : 0;
        memcpy(data, bytes.constData() + offset, n);
        offset += n;
        return n;
    }
    void complete(const QByteArray &body, const QString &mime, bool ok) {
        if (isFinished())
            return;
        bytes = body;
        setHeader(QNetworkRequest::ContentTypeHeader, mime);
        setHeader(QNetworkRequest::ContentLengthHeader, bytes.size());
        setAttribute(QNetworkRequest::HttpStatusCodeAttribute, ok ? 200 : 404);
        setFinished(true);
        if (ok)
            emit readyRead();
        else {
            setError(ContentNotFoundError, "Missing preview");
            emit errorOccurred(error());
        }
        emit finished();
    }
};

class Assets final : public QObject, public QQmlNetworkAccessManagerFactory {
    QMutex lock;
    QHash<int, Preview *> pending;
    int next = 0;
    class Network final : public QNetworkAccessManager {
        Assets *assets;

      public:
        Network(Assets *owner, QObject *parent) : QNetworkAccessManager(parent), assets(owner) {}
        QNetworkReply *createRequest(Operation op, const QNetworkRequest &req,
                                     QIODevice *device) override {
            const auto url = req.url();
            if (op == GetOperation && url.scheme() == "https") {
                QNetworkRequest external(req);
                external.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                                      QNetworkRequest::NoLessSafeRedirectPolicy);
                external.setTransferTimeout(15000);
                return QNetworkAccessManager::createRequest(op, external, device);
            }
            auto reply = new Preview(req, this);
            if (op == GetOperation && url.toEncoded().startsWith("frameui://localhost/"))
                assets->request(reply);
            else
                QTimer::singleShot(0, reply, &Preview::abort);
            return reply;
        }
    };

  public:
    QNetworkAccessManager *create(QObject *parent) override { return new Network(this, parent); }
    void request(Preview *reply) {
        QMutexLocker guard(&lock);
        int id = ++next;
        pending.insert(id, reply);
        connect(
            reply, &QObject::destroyed, reply,
            [this, id] {
                QMutexLocker guard(&lock);
                pending.remove(id);
            },
            Qt::DirectConnection);
        const auto url = reply->url().toEncoded();
        QMetaObject::invokeMethod(
            this, [id, url] { report({{"resource", id}, {"url", QString::fromUtf8(url)}}); },
            Qt::QueuedConnection);
    }
    void deliver(const Object &m, const QByteArray &bytes) {
        QMutexLocker guard(&lock);
        if (auto *reply = pending.take(m["resource"].toInt())) {
            const auto type = m["mime"].toString();
            const bool ok = m["ok"].toBool();
            QMetaObject::invokeMethod(
                reply, [reply, bytes, type, ok] { reply->complete(bytes, type, ok); },
                Qt::QueuedConnection);
        }
    }
};

class Manager final : public PipeInput {
    Q_OBJECT
    Assets assets;
    QQmlApplicationEngine engine;
    QQuickWindow *window = nullptr;
    QString prefsFile;
    Object prefs;
    void state() {
        report({{"active", window->isVisible() && window->isActive() &&
                               window->visibility() != QWindow::Minimized},
                {"minimized", window->visibility() == QWindow::Minimized}});
    }
    void start(const Object &init) {
        const auto storage = init["storage"].toString();
        if (!storage.isEmpty()) {
            prefsFile = QDir::cleanPath(storage + "/../quick-library.json");
            QFile f(prefsFile);
            if (f.open(QIODevice::ReadOnly))
                prefs = QJsonDocument::fromJson(f.read(256 * 1024)).object();
            else {
                const auto old = legacyChoices(storage);
                for (auto it = old.begin(); it != old.end(); ++it)
                    prefs.insert(it.key(),
                                 QJsonDocument::fromJson(it.value().toString().toUtf8()).object());
            }
        }
        engine.setNetworkAccessManagerFactory(&assets);
        engine.rootContext()->setContextProperty("bridge", this);
        engine.load(QUrl("qrc:/ui/Main.qml"));
        if (!engine.rootObjects().isEmpty())
            window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        if (!window) {
            qApp->exit(2);
            return;
        }
        window->setTitle(init["title"].toString());
        window->setIcon(QIcon::fromTheme(QGuiApplication::desktopFileName()));
        window->resize(QSize(1360, 860).boundedTo(window->screen()->availableSize()));
        connect(window, &QWindow::activeChanged, this, &Manager::state);
        connect(window, &QWindow::visibilityChanged, this, &Manager::state);
        window->show();
        send({{"cmd", "bootstrap"}});
    }
    void received(const Object &m, const QByteArray &data) override {
        if (m.contains("exit"))
            qApp->quit();
        else if (!window) {
            const auto init = m["init"].toObject();
            if (init["manager"].toBool())
                start(init);
            else
                qApp->exit(2);
        } else if (m.contains("resource"))
            assets.deliver(m, data);
        else if (m.contains("dialog"))
            report({{"picked", pick(nullptr, m)}});
        else if (m.contains("focus")) {
            if (window->visibility() == QWindow::Minimized)
                window->setWindowState(Qt::WindowNoState);
            window->show();
#ifdef HAVE_KF6
            if (m["token"].isString())
                KWindowSystem::setCurrentXdgActivationToken(m["token"].toString());
            KWindowSystem::activateWindow(window);
#else
            window->requestActivate();
#endif
        } else if (m.contains("event"))
            emit message(m["event"].toString(), m["data"].toString());
#ifdef FRUSTLESS_LIVE_TESTS
        else if (m.contains("test")) {
            if (m.contains("grab"))
                window->grabWindow().save(m["grab"].toString());
            emit test(m["test"].toString());
        }
#endif
    }

  public:
    Q_INVOKABLE void send(const QJsonObject &payload) {
        report({{"origin", "frameui://localhost/index.html"},
                {"ipc", QString::fromUtf8(QJsonDocument(payload).toJson(QJsonDocument::Compact))}});
    }
    Q_INVOKABLE void drop(const QList<QUrl> &urls) {
        QJsonArray paths;
        for (const auto &url : urls)
            if (url.isLocalFile())
                paths.append(url.toLocalFile());
        if (!paths.isEmpty())
            report({{"drop", paths}});
    }
    Q_INVOKABLE bool copyId(const QString &id) {
        if (id.isEmpty() || id.size() > 256 || id.contains(QChar::Null) || id.contains('\n'))
            return false;
#ifdef FRUSTLESS_LIVE_TESTS
        if (qEnvironmentVariableIsSet("FRUSTLESS_TEST_COPY")) {
            report({{"copied",id}});
            return true;
        }
#endif
        QGuiApplication::clipboard()->setText(id, QClipboard::Clipboard);
        return QGuiApplication::clipboard()->text(QClipboard::Clipboard) == id;
    }
    Q_INVOKABLE QString paste() {
        const auto *mime = QGuiApplication::clipboard()->mimeData();
        if (!mime || !mime->hasImage())
            return "No image on the clipboard";
        QByteArray bytes = mime->data("image/png");
        if (bytes.isEmpty()) {
            QBuffer buffer(&bytes);
            buffer.open(QIODevice::WriteOnly);
            if (!QGuiApplication::clipboard()->image().save(&buffer, "PNG"))
                return "Could not convert image";
        }
        if (bytes.size() > 48 * 1024 * 1024)
            return "Image exceeds 48 MiB";
        send({{"cmd", "importPastedImage"},
              {"data", QString::fromLatin1(bytes.toBase64())},
              {"title", QDateTime::currentDateTime().toString("yyyy-MM-dd hh.mm.ss")}});
        return {};
    }
    Q_INVOKABLE QString color(const QString &current) {
        const auto c = QColorDialog::getColor(QColor(current));
        return c.isValid() ? c.name() : current;
    }
    Q_INVOKABLE QJsonObject choices(const QString &key) { return prefs.value(key).toObject(); }
    Q_INVOKABLE void saveChoices(const QString &key, const QJsonObject &value) {
        if (prefsFile.isEmpty() || prefs.value(key).toObject() == value)
            return;
        prefs.insert(key, value);
        QDir().mkpath(QFileInfo(prefsFile).absolutePath());
        QSaveFile f(prefsFile);
        if (f.open(QIODevice::WriteOnly)) {
            f.write(QJsonDocument(prefs).toJson());
            f.commit();
        }
    }
    Q_INVOKABLE QJsonObject translations(const QString &language) {
        QFile f(":/i18n/" + language + ".json");
        if (language != "en" && !language.contains('/') && f.open(QIODevice::ReadOnly))
            return QJsonDocument::fromJson(f.readAll()).object();
        return {};
    }
  signals:
    void message(QString name, QString data);
    void test(QString action);
};
} // namespace
int main(int argc, char **argv) {
    QApplication app(argc, argv);
    QGuiApplication::setDesktopFileName("io.github.Bilazzzz.frustless_kde.Manager");
    app.setApplicationName("FRustless-KDE");
    Manager manager;
    return app.exec();
}
#include "manager.moc"
