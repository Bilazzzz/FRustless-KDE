#pragma once

#include <QDir>
#include <QFileInfo>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSqlDatabase>
#include <QSqlQuery>
#include <QStringDecoder>
#include <QVariant>

// Only used for the bundled, trusted manager document. Never open a profile
// from a wallpaper. WebKit stored localStorage strings as UTF-16LE blobs.
inline QJsonObject readLegacyChoices(const QSqlDatabase &db) {
    QJsonObject result;
    QSqlQuery query(db);
    if (!query.exec("SELECT key,value FROM ItemTable "
                    "WHERE key IN ('frustless-kde.library','FRustless-KDE.discover') "
                    "AND length(value) BETWEEN 2 AND 65536 LIMIT 2"))
        return result;
    while (query.next()) {
        const auto value = query.value(1);
        QString json;
        if (value.metaType().id() == QMetaType::QByteArray) {
            QStringDecoder decoder(QStringDecoder::Utf16LE);
            json = decoder(value.toByteArray());
            if (decoder.hasError())
                continue;
        } else
            json = value.toString();
        const auto doc = QJsonDocument::fromJson(json.toUtf8());
        if (doc.isObject())
            result.insert(query.value(0).toString(),
                          QString::fromUtf8(doc.toJson(QJsonDocument::Compact)));
    }
    return result;
}

inline QJsonObject legacyChoices(const QString &storage) {
    if (storage.isEmpty())
        return {};
    const QFileInfo old(
        QDir::cleanPath(storage + "/../ui-webview/localstorage/frameui_localhost_0.localstorage"));
    if (!old.isFile() || old.isSymLink() || old.size() > 8 * 1024 * 1024)
        return {};
    const QString name = QStringLiteral("legacy-choices");
    QJsonObject choices;
    {
        auto db = QSqlDatabase::addDatabase("QSQLITE", name);
        db.setDatabaseName(old.absoluteFilePath());
        db.setConnectOptions("QSQLITE_OPEN_READONLY;QSQLITE_BUSY_TIMEOUT=25");
        if (db.open())
            choices = readLegacyChoices(db);
    }
    QSqlDatabase::removeDatabase(name);
    return choices;
}
