#pragma once
#include <QtWidgets>
#include <cerrno>
#include <cstdio>
#include <utility>
#include <unistd.h>
using Object = QJsonObject;
inline void report(const Object &obj) {
    const auto bytes = QJsonDocument(obj).toJson(QJsonDocument::Compact);
    if (fwrite(bytes.data(), 1, bytes.size(), stdout) != size_t(bytes.size()) ||
        fputc('\n', stdout) == EOF || fflush(stdout))
        qApp->quit();
}

class PipeInput : public QObject {
    virtual void received(const Object &msg, const QByteArray &data) = 0;
    QSocketNotifier notifier{STDIN_FILENO, QSocketNotifier::Read};
    QByteArray bytes;
    Object header;
    void readReady() {
        char chunk[65536];
        const auto n = read(STDIN_FILENO, chunk, sizeof chunk);
        if (n < 0 && (errno == EINTR || errno == EAGAIN))
            return;
        if (n <= 0) {
            notifier.setEnabled(false);
            qApp->quit();
            return;
        }
        bytes.append(chunk, n);
        // One last read can also contain the start of the next packet.
        constexpr int limit = 256 * 1024 * 1024; // browse::MAX_MEDIA_BYTES
        if (bytes.size() > limit + qsizetype(sizeof chunk)) {
            qApp->exit(2);
            return;
        }
        for (;;) {
            if (header.isEmpty()) {
                const auto end = bytes.indexOf('\n');
                if (end < 0)
                    return;
                header = QJsonDocument::fromJson(bytes.left(end)).object();
                bytes.remove(0, end + 1);
            }
            const int size = header["size"].toInt();
            if (size < 0 || size > limit || header.isEmpty()) {
                qApp->exit(2);
                return;
            }
            if (bytes.size() < size)
                return;
            const auto msg = std::exchange(header, {});
            // Do not retain a large preview's capacity in the input buffer after delivery.
            const auto data =
                bytes.size() == size && size ? std::exchange(bytes, QByteArray()) : bytes.left(size);
            if (!bytes.isEmpty() && size) {
                bytes.remove(0, size);
                if (bytes.capacity() > 1024 * 1024)
                    bytes.squeeze();
            }
            received(msg, data);
        }
    }

  public:
    PipeInput() {
        connect(&notifier, &QSocketNotifier::activated, this, [this] { readReady(); });
    }
};
