// Isolated, off-the-record Qt WebEngine host for web wallpapers only.
#include "common.h"
#include "digitalclock.h"
#include <QAuthenticator>
#include <QWebEngineCertificateError>
#include <QWebEngineDownloadRequest>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScriptCollection>
#include <QWebEngineSettings>
#include <QWebEngineView>
#include <QtWidgets>
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
#include <QWebEnginePermission>
#endif
#include <cerrno>
#include <cstdio>
#include <memory>
#include <unistd.h>
#include <utility>

namespace {
class Page final : public QWebEnginePage {
    const bool redirects;
    const QString allowed;
    // Only the document-creation closure in the top frame knows this prefix.
    // Wallpaper messages are also authenticated independently by Rust.
    const QString prefix = QUuid::createUuid().toString();

  public:
    Page(QWebEngineProfile *profile, const Object &init, QObject *parent)
        : QWebEnginePage(profile, parent), redirects(init["redirects"].toBool()),
          allowed(init["origin"].toString()) {
        QWebEngineScript script;
        script.setInjectionPoint(QWebEngineScript::DocumentCreation);
        script.setWorldId(QWebEngineScript::MainWorld);
        script.setRunsOnSubFrames(false);
        const QString bridge = init["preload"].toString();
        // Bind before author scripts run. Never expose Qt objects, a generic
        // eval channel, a filesystem API or IPC credentials to the document.
        script.setSourceCode(
            "(()=>{const log=console.info.bind(console); const __framePost=body=>log('" + prefix +
            "'+body);\n" + bridge + "\n})();");
        scripts().insert(script);
        settings()->setAttribute(QWebEngineSettings::PlaybackRequiresUserGesture, false);
        settings()->setAttribute(QWebEngineSettings::JavascriptCanOpenWindows, false);
        settings()->setAttribute(QWebEngineSettings::LocalContentCanAccessFileUrls, false);
        settings()->setAttribute(QWebEngineSettings::JavascriptCanAccessClipboard, false);
        settings()->setUnknownUrlSchemePolicy(QWebEngineSettings::DisallowUnknownUrlSchemes);
        setBackgroundColor(Qt::black);
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
        connect(this, &QWebEnginePage::permissionRequested, this,
                [](QWebEnginePermission p) { p.deny(); });
#else
        connect(this, &QWebEnginePage::featurePermissionRequested, this,
                [this](auto origin, auto feature) {
                    setFeaturePermission(origin, feature, PermissionDeniedByUser);
                });
#endif
#ifdef FRUSTLESS_LIVE_TESTS
        // Only the test binary can accept the ephemeral localhost fixture.
        connect(this, &QWebEnginePage::certificateError, this, [](QWebEngineCertificateError e) {
            if (e.url().host() == "127.0.0.1")
                e.acceptCertificate();
        });
#endif
        connect(this, &QWebEnginePage::authenticationRequired, this,
                [](const QUrl &, QAuthenticator *auth) { *auth = QAuthenticator(); });
    }
    bool acceptNavigationRequest(const QUrl &url, NavigationType, bool main) override {
        if (!main)
            return url.scheme() == "https" || url.scheme() == "http" || url.scheme() == "about" ||
                   url.scheme() == "data" || url.scheme() == "blob";
        return url.toString().startsWith(allowed) || url.toString() == "about:blank" ||
               (redirects && url.scheme() == "https");
    }
    void javaScriptConsoleMessage(JavaScriptConsoleMessageLevel, const QString &line, int,
                                  const QString &) override {
        if (line.startsWith(prefix)) {
            // url() can still be the previous page during DocumentCreation;
            // check the committed document inside the injection, not a referrer.
            report({{"ipc", line.mid(prefix.size())}, {"origin", allowed}});
        }
    }
    QStringList chooseFiles(FileSelectionMode, const QStringList &, const QStringList &) override {
        return {};
    }
    QWebEnginePage *createWindow(WebWindowType) override { return nullptr; }
    void javaScriptAlert(const QUrl &, const QString &) override {}
    bool javaScriptConfirm(const QUrl &, const QString &) override { return false; }
    bool javaScriptPrompt(const QUrl &, const QString &, const QString &, QString *) override {
        return false;
    }
};

class Window final : public QWidget {
    const bool interactive;
    const QUrl entry;
    QWebEngineView *view;
    Page *page;
    QLabel *still;
    QStackedLayout *stack;
    int crashes = 0;
    bool muted, paused = false;
    void freeze() {
        if (!paused || stack->currentWidget() == still)
            return;
        // The backing window remains mapped while the Chromium surface sleeps.
        still->setPixmap(view->grab());
        stack->setCurrentWidget(still);
        page->setVisible(false);
        page->setLifecycleState(QWebEnginePage::LifecycleState::Frozen);
    }

  public:
    Window(QWebEngineProfile *profile, const Object &init)
        : interactive(init["interactive"].toBool()), entry(init["url"].toString()),
          muted(init["muted"].toBool()) {
        setWindowTitle(init["title"].toString());
        stack = new QStackedLayout(this);
        stack->setContentsMargins(0, 0, 0, 0);
        still = new QLabel(this);
        still->setScaledContents(true);
        view = new QWebEngineView(this);
        page = new Page(profile, init, view);
        view->setPage(page);
        if (init["devtools"].toBool()) {
            auto *shortcut = new QShortcut(QKeySequence(Qt::Key_F12), this);
            connect(shortcut, &QShortcut::activated, this, [this] {
                if (page->devToolsPage())
                    return;
                auto *tools = new QWebEngineView(this);
                tools->setWindowFlag(Qt::Window);
                tools->setAttribute(Qt::WA_DeleteOnClose);
                page->setDevToolsPage(tools->page());
                tools->show();
            });
        }
        page->setAudioMuted(muted);
        view->setContextMenuPolicy(Qt::NoContextMenu);
        view->setAcceptDrops(false);
        stack->addWidget(view);
        stack->addWidget(still);
        setWindowFlags(Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus);
        setAttribute(Qt::WA_ShowWithoutActivating);
        if (!interactive && !init["devtools"].toBool())
            setWindowFlag(Qt::WindowTransparentForInput);
        resize(init["width"].toInt(), init["height"].toInt());
        connect(page, &QWebEnginePage::renderProcessTerminated, this, [this](auto status, int) {
            if (status == QWebEnginePage::NormalTerminationStatus)
                return;
            if (++crashes > 3) {
                qApp->exit(1);
                return;
            }
            QTimer::singleShot(200, this, [this] { page->load(entry); });
        });
        connect(page, &QWebEnginePage::loadFinished, this, [this](bool ok) {
            if (!ok)
                return;
            if (page->url().scheme() == "https")
                report({{"remote", page->url().toString()}});
            if (paused)
                QTimer::singleShot(100, this, [this] { freeze(); });
        });
        page->load(entry);
    }
    void command(const Object &m) {
        if (m.contains("exit"))
            qApp->quit();
        else if (m.contains("eval"))
            page->runJavaScript(m["eval"].toString());
        else if (m.contains("width"))
            resize(m["width"].toInt(), m["height"].toInt());
        else if (m.contains("muted")) {
            muted = m["muted"].toBool();
            page->setAudioMuted(muted || paused);
        } else if (m.contains("paused")) {
            paused = m["paused"].toBool();
            page->setAudioMuted(muted || paused);
            if (paused) {
                QTimer::singleShot(120, this, [this] { freeze(); });
            } else {
                page->setLifecycleState(QWebEnginePage::LifecycleState::Active);
                stack->setCurrentWidget(view);
                still->clear();
            }
        }
#ifdef FRUSTLESS_LIVE_TESTS
        else if (m.contains("query")) {
            if (m["query"].toString() == "__frozen") {
                report({{"answer", stack->currentWidget() == still && !still->pixmap().isNull()
                                       ? "true"
                                       : "false"}});
            } else
                page->runJavaScript(m["query"].toString(), [](const QVariant &v) {
                    const auto array = QJsonDocument(QJsonArray{QJsonValue::fromVariant(v)})
                                           .toJson(QJsonDocument::Compact);
                    report({{ "answer", QString::fromUtf8(array.mid(1, array.size() - 2)) }});
                });
        }
#endif
    }

  protected:
    void enterEvent(QEnterEvent *) override {
        if (interactive)
            report({{"pointer", true}});
    }
    void leaveEvent(QEvent *) override {
        if (interactive)
            report({{"pointer", false}});
    }
};

// Bounded, non-blocking input. A message can be split at any byte, including
// inside a thumbnail or inside a multibyte character in a project name.
class Input final : public PipeInput {
    std::unique_ptr<QWebEngineProfile> profile;
    std::unique_ptr<Window> window;
    std::unique_ptr<DigitalClock> clock;
    void received(const Object &msg, const QByteArray &) override {
        if (clock)
            return clock->command(msg);
        if (!window) {
            const Object init = msg["init"].toObject();
            if (init["manager"].toBool() || init["origin"].toString().isEmpty()) {
                qApp->exit(2);
                return;
            }
            if (init["clockFps"].toInt() > 0 && DigitalClock::supported()) {
                clock = std::make_unique<DigitalClock>(init);
                clock->show();
                return;
            }
            profile = std::make_unique<QWebEngineProfile>();
            profile->setHttpCacheMaximumSize(16 * 1024 * 1024);
            connect(profile.get(), &QWebEngineProfile::downloadRequested, this,
                    [](auto *d) { d->cancel(); });
            QGuiApplication::setDesktopFileName("io.github.Bilazzzz.frustless_kde.Wallpaper");
            window = std::make_unique<Window>(profile.get(), init);
            window->show();
        } else
            window->command(msg);
    }
};
} // namespace

int main(int argc, char **argv) {
    if (argc != 1 || qEnvironmentVariableIsSet("QTWEBENGINE_DISABLE_SANDBOX"))
        return 2;
    QApplication::setAttribute(Qt::AA_ShareOpenGLContexts);
    QApplication app(argc, argv);
    app.setApplicationName("FRustless-KDE");
    Input input;
    return app.exec();
}
