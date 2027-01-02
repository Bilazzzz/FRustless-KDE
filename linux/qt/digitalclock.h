#pragma once
#include <array>
#include <QOpenGLContext>
#include <QOpenGLWindow>
#include <QOpenGLPaintDevice>
#include "common.h"

// Strictly matched local HH : MM : SS template. No script engine, external
// fonts or network access. Reuse digit positions between second ticks.
class DigitalClock final : public QOpenGLWindow {
    QFont f;
    QTimer tick;
    QElapsedTimer elapsed;
    qint64 phase = 0;
    QString last;
    std::array<qreal, 12> offsets{};
    qreal advanceWidth = 0;
    bool presented = false;
    QEasingCurve ease{QEasingCurve::BezierSpline};
    void advance() {
        const QString now = QTime::currentTime().toString("hh : mm : ss");
        if (last != now) {
            last = now;
            const QFontMetricsF fm(f);
            advanceWidth = 0;
            for (qsizetype i = 0; i < now.size(); ++i) {
                offsets[i] = advanceWidth;
                advanceWidth += fm.horizontalAdvance(now.at(i));
            }
        }
        update();
    }

  public:
    static bool supported() {
        QOpenGLContext probe;
        return probe.create() &&
               QFontDatabase::addApplicationFont(":/iceland/Iceland-Regular.ttf") >= 0;
    }
    explicit DigitalClock(const Object &init) {
        setTitle(init["title"].toString());
        setFlags(Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus |
                 Qt::WindowTransparentForInput);

        f.setFamily("Iceland");
        f.setPixelSize(100);
        f.setHintingPreference(QFont::PreferNoHinting);

        resize(init["width"].toInt(), init["height"].toInt());
        ease.addCubicBezierSegment({.25, .1}, {.25, 1}, {1, 1});
        tick.setTimerType(Qt::PreciseTimer);
        tick.setInterval(qMax(1, qRound(1000.0 / qBound(1, init["clockFps"].toInt(), 240))));
        connect(&tick, &QTimer::timeout, this, &DigitalClock::advance);
        elapsed.start();
        advance();
        tick.start();
    }
    void command(const Object &m) {
        if (m.contains("exit"))
            qApp->quit();
        else if (m.contains("width"))
            resize(m["width"].toInt(), m["height"].toInt());
        else if (m.contains("paused")) {
            if (m["paused"].toBool()) {
                if (tick.isActive())
                    phase = (phase + elapsed.elapsed()) % 2500;
                tick.stop();
            } else if (!tick.isActive()) {
                elapsed.restart();
                advance();
                tick.start();
            }
        }
    }

  protected:
    void paintGL() override {
        QOpenGLPaintDevice dev(size() * devicePixelRatio());
        dev.setDevicePixelRatio(devicePixelRatio());
        QPainter p(&dev);
        p.setFont(f);
        p.fillRect(0, 0, width(), height(), Qt::black);
        const QFontMetricsF fm(f, &dev);
        const auto ms = (phase + (tick.isActive() ? elapsed.elapsed() : 0)) % 2500;
        const auto opacity = ms < 1250 ? 1 - ease.valueForProgress(ms / 1250.0)
                                       : ease.valueForProgress((ms - 1250) / 1250.0);
        const qreal x = (width() - advanceWidth) / 2;
        // Blink rounds the two halves of the font leading before placing the baseline.
        const qreal y = qRound((height() + fm.ascent() - fm.descent()) / 2);
        for (qsizetype i = 0; i < last.size(); ++i) {
            const bool colon = last.at(i) == ':';
            p.setPen(QColor::fromRgbF(1, 1, 1, colon ? opacity : 1));
            if (!last.at(i).isSpace())
                p.drawText(QPointF(x + offsets[i], y), QString(last.at(i)));
        }
        p.end();
        if (!presented) {
            presented = true;
            report({{"clockPresented", true}});
        }
    }
};
