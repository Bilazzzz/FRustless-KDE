// Standalone on purpose: the scene renderer does not link a toolkit. Only
// changed track metadata needs font fallback and complex-script shaping.
#include <QFile>
#include <QGuiApplication>
#include <QImage>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPainter>
#include <cstdio>

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    QFile input;
    if (!input.open(stdin, QIODevice::ReadOnly))
        return 1;
    const auto fields = QJsonDocument::fromJson(input.readAll()).object();
    const int w = fields["width"].toInt(), h = fields["height"].toInt();
    if (w < 1 || h < 1 || w > 16384 || h > 4096)
        return 1;
    QImage image(w, h, QImage::Format_RGBA8888_Premultiplied);
    if (image.isNull())
        return 1;
    image.fill(Qt::transparent);
    QPainter painter(&image);
    painter.setRenderHint(QPainter::TextAntialiasing);
    const double badge = qBound(11.5, h * .12, 16.5), title = qBound(24., h * .34, 62.);
    const double radius = qMax(3.2, badge * .28), gap = radius * 3.1;
    const bool centered = fields["centered"].toBool();
    auto row = [&](const char *key, double px, double y, QColor color, double inset = 0.) {
        QFont font("Sans");
        font.setPixelSize(qRound(px));
        font.setBold(key == QByteArrayLiteral("title"));
        if (inset)
            font.setLetterSpacing(QFont::AbsoluteSpacing, px * .12);
        painter.setFont(font);
        painter.setPen(color);
        const QFontMetricsF metrics(font);
        const auto text =
            metrics.elidedText(fields[key].toString().replace('\n', ' ').replace('\r', ' '),
                               Qt::ElideRight, qMax(1., w - inset));
        const double offset =
            centered ? qMax(0., (w - inset - metrics.horizontalAdvance(text)) * .5) : 0.;
        painter.drawText(QPointF(inset + offset, y + px * .93), text);
        return offset;
    };
    const auto left =
        row("badge", badge, qRound(h * .05), QColor::fromRgbF(.957, .965, .988, .82), gap);
    row("title", title, qRound(h * .23), Qt::white);
    row("artist", qBound(15., h * .19, 34.), qRound(qRound(h * .23) + title * 1.24),
        QColor::fromRgbF(.941, .953, .98, .9));
    painter.end();
    const float dot[] = {float(left + radius + 1.), float(qRound(h * .05) + badge * .58),
                         float(radius)};
    return fwrite(dot, sizeof dot, 1, stdout) != 1 ||
           fwrite(image.constBits(), size_t(image.sizeInBytes()), 1, stdout) != 1;
}
