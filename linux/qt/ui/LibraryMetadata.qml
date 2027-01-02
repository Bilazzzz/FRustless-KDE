import QtQuick

// No polling. Inspect only fields requested by the active library, in bounded
// pages. Filters see the completed pass, not 32 more jumping tiles per reply.
QtObject {
    id: probe
    required property var entries
    required property var fields
    required property bool enabled
    property var cache: new Map()
    property bool pending: false
    property int column: 0
    property int cursor: 0
    property int revision: 0
    property bool discard: false

    function record(w) {
        const item = cache.get(w.path);
        return item?.updated === w.updatedAt ? item : undefined;
    }
    function value(w, field) {
        // Dependencies on a JS Map's contents are not tracked by Qt.
        const version = revision;
        return record(w)?.[field];
    }
    function restart() {
        column = 0;
        cursor = 0;
        Qt.callLater(advance);
    }
    function refresh() {
        discard = pending;
        cache = new Map();
        restart();
    }
    onEntriesChanged: restart()
    onFieldsChanged: restart()
    onEnabledChanged: if (enabled) Qt.callLater(advance)
    function advance() {
        if (pending || !enabled)
            return;
        while (column < fields.length) {
            const field = fields[column];
            const indices = [];
            while (cursor < entries.length && indices.length < 32) {
                const index = cursor++;
                if (record(entries[index])?.[field] === undefined)
                    indices.push(index);
            }
            if (indices.length) {
                pending = true;
                win.cmd('inspectLibrary', { field, indices });
                return;
            }
            ++column;
            cursor = 0;
        }
        if (fields.length)
            ++revision;
    }
    function receive(data) {
        pending = false;
        if (!data || !data.rows.length) {
            discard = false;
            return;
        }
        if (!discard) {
            for (const [path, updated, result] of data.rows) {
                let item = cache.get(path);
                if (item?.updated !== updated || !item) {
                    item = { updated };
                    cache.set(path, item);
                }
                item[data.field] = result;
            }
        }
        discard = false;
        Qt.callLater(advance);
    }
    function resolution(w) {
        const pair = value(w, 'resolution');
        if (pair === undefined)
            return '';
        if (!pair)
            return 'none';
        const [width, height] = pair;
        if (height > width)
            return 'portrait';
        if (width >= height * 2)
            return 'ultrawide';
        // Same 90% area thresholds as the original library for cropped art.
        const area = width * height;
        if (area >= 3840 * 2160 * .9)
            return '4k';
        if (area >= 2560 * 1440 * .9)
            return '1440p';
        return area >= 1920 * 1080 * .9 ? '1080p' : 'low';
    }
    function summary(w) {
        const pair = value(w, 'resolution');
        const bytes = value(w, 'size');
        return [pair?.join(' × '), bytes ? (bytes / 1048576).toFixed(1) + ' MiB' : '', value(w, 'sound') ? win.tr('filter.withSound', 'With sound') : ''].filter(Boolean).join('  ·  ');
    }
}
