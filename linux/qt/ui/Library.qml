import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

RowLayout {
    id: library
    spacing: 10
    property var prefs: bridge.choices('frustless-kde.library')
    property var selectedSet: []
    property string anchorKey: ''
    readonly property var markedKeys: new Set(selectedSet)
    readonly property var folderKeys: group ? new Set(group.items) : null
    readonly property var hiddenKeys: {
        if (!win.settings.hideFolderedInAll || group)
            return null;
        const keys = new Set();
        for (const f of folders)
            for (const k of f.items)
                keys.add(k);
        return keys;
    }
    readonly property var genres: {
        const tags = new Set();
        for (const w of win.entries)
            for (const tag of w.tags || [])
                tags.add(tag);
        return [''].concat(Array.from(tags).sort());
    }
    // Pasted Workshop links are exact local lookups, not network requests.
    function workshopId(q) {
        const page = q.match(/^steam:\/\/url\/communityfilepage\/(\d{6,15})(?:[/?#]|$)/i);
        if (page)
            return page[1];
        if (!/^(?:https?:\/\/)?(?:www\.)?steamcommunity\.com\/(?:sharedfiles|workshop)\/filedetails\/?\?/i.test(q))
            return '';
        return q.match(/[?&]id=(\d{6,15})(?:[&#]|$)/i)?.[1] || '';
    }
    property var folders: win.settings.libraryFolders || []
    property string folder: prefs.folder || ''
    property var group: folders.find(f => f.id === folder)
    property string density: prefs.density || 'medium'
    property string sortBy: prefs.sortBy || 'title'
    property bool filters: false
    property string searchTerm: ''
    readonly property alias details: details
    LibraryMetadata {
        id: details
        entries: win.entries
        enabled: library.visible && win.active && win.visibility !== Window.Minimized
        fields: [library.prefs.resolutions?.length && 'resolution', library.prefs.withSound && 'sound', library.sortBy === 'size' && 'size'].filter(Boolean)
    }
    function refresh() {
        details.refresh();
        win.cmd('refreshLibrary');
    }
    property var filtered: {
        const q = searchTerm.toLowerCase().trim();
        const workshop = workshopId(q);
        const fav = win.page === 'favorites';
        const rows = win.entries.filter(w => {
            if (fav && !w.isFavorite)
                return false;
            if (folderKeys && !folderKeys.has(w.normKey))
                return false;
            if (!q && !fav && hiddenKeys?.has(w.normKey))
                return false;
            if (workshop && String(w.id) !== workshop)
                return false;
            if ((prefs.typesOff || []).includes(w.wallpaperType) || (prefs.ratingsOff || []).includes(w.contentRating))
                return false;
            if (prefs.withSound && details.value(w, 'sound') === false)
                return false;
            if (prefs.resolutions?.length) {
                const group = details.resolution(w);
                if (group && !prefs.resolutions.includes(group))
                    return false;
            }
            if (prefs.audioOnly && !w.audioReactive || prefs.mediaOnly && !w.mediaIntegration || prefs.customizableOnly && !w.properties?.length)
                return false;
            if (prefs.hideAnime && w.tags?.includes('Anime') || (prefs.tags || []).some(t => !w.tags?.includes(t)))
                return false;
            return !q || !!workshop || [w.title, w.id, w.wallpaperType].concat(w.tags || []).join(' ').toLowerCase().includes(q);
        });
        if (sortBy === 'size')
            return rows.sort((a, b) => (details.value(b, 'size') || 0) - (details.value(a, 'size') || 0));
        const key = {
            type: 'wallpaperType',
            added: 'addedAt',
            updated: 'updatedAt'
        }[sortBy] || sortBy;
        return rows.sort((a, b) => typeof a[key] === 'number' ? b[key] - a[key] : String(a[key] || '').localeCompare(String(b[key] || '')));
    }
    onFilteredChanged: {
        if (!win.started)
            return;
        if (selectedSet.length) {
            const visibleKeys = new Set(filtered.map(w => w.key));
            selectedSet = selectedSet.filter(k => visibleKeys.has(k));
            if (!visibleKeys.has(anchorKey))
                anchorKey = '';
        }
        if (!filtered.some(w => w.key === win.selected))
            win.selected = selectedSet[0] || filtered[0]?.key || '';
    }
    function setPref(key, v) {
        let next = Object.assign({}, prefs);
        next[key] = v;
        prefs = next;
        store();
    }
    function store() {
        bridge.saveChoices('frustless-kde.library', Object.assign({}, prefs, {
            folder: folder,
            density: density,
            sortBy: sortBy
        }));
    }
    function toggle(key, v) {
        const a = prefs[key] || [];
        setPref(key, a.includes(v) ? a.filter(t => t !== v) : a.concat(v));
    }
    function choose(item, modifiers, context) {
        const key = item.key;
        if (context && markedKeys.has(key)) {
            win.selected = key;
            return;
        }
        if (!context && (modifiers & Qt.ShiftModifier)) {
            let from = filtered.findIndex(w => w.key === anchorKey);
            if (from === -1)
                from = filtered.findIndex(w => w.key === win.selected);
            const to = filtered.findIndex(w => w.key === key);
            if (from >= 0 && to >= 0) {
                anchorKey = filtered[from].key;
                selectedSet = filtered.slice(Math.min(from, to), Math.max(from, to) + 1).map(w => w.key);
                win.selected = key;
                return;
            }
        }
        if (!context && (modifiers & Qt.ControlModifier)) {
            const list = selectedSet.length ? selectedSet : [win.selected];
            selectedSet = list.includes(key) ? list.filter(k => k !== key) : list.concat(key);
            win.selected = markedKeys.has(key) ? key : selectedSet[selectedSet.length - 1] || key;
        } else {
            selectedSet = [];
            win.selected = key;
        }
        anchorKey = win.selected;
    }
    function apply(w) {
        if (w?.path && !['Application', 'Unknown'].includes(w.wallpaperType))
            win.cmd('applyWallpaper', {
                path: w.path,
                title: w.title,
                monitor_key: win.monitor,
                save_default: true
            });
    }
    function stats() {
        const t = grid.itemAtIndex(grid.indexAt(grid.contentX + 10, grid.contentY + 10));
        return [grid.count, t?.ready || false, grid.cellWidth, grid.cellHeight, grid.width, grid.height, selectedSet.length, win.selected];
    }
    function test(v) {
        if (v === 'end')
            grid.positionViewAtEnd();
        else if (v === 'start')
            grid.positionViewAtBeginning();
        else if (v === 'focus')
            search.forceActiveFocus();
        else if (v === 'filter')
            searchTerm = 'Tile 501';
        else if (v === 'workshop')
            searchTerm = 'https://steamcommunity.com/sharedfiles/filedetails/?id=90001234&l=english';
        else if (v === 'details') {
            filters = true;
            setPref('withSound', true);
            toggle('resolutions', '4k');
            sortBy = 'size';
        } else if (v === 'detailsReset') {
            filters = false;
            sortBy = 'title';
            prefs = {};
            store();
        } else if (v === 'range') {
            choose(filtered[6], 0, false);
            choose(filtered[2], Qt.ShiftModifier, false);
            choose(filtered[4], 0, true);
            inspector.membership(0, true);
        } else if (v === 'hide')
            hideFiled.clicked();
        else if (v === 'copy')
            inspector.testCopy();
        else if (v === 'apply')
            apply(win.current);
        else
            searchTerm = '';
    }
    Tile {
        Layout.fillWidth: true
        Layout.fillHeight: true
        color: '#ac141727'
        radius: 14
        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 1
            spacing: 0
            RowLayout {
                Layout.fillWidth: true
                Layout.margins: 10
                spacing: 8
                Field {
                    id: search
                    Layout.fillWidth: true
                    Layout.maximumWidth: 205
                    placeholderText: win.tr('library.searchPlaceholder', 'Search wallpapers or ID')
                    onTextChanged: searchDelay.restart()
                    Timer {
                        id: searchDelay
                        interval: 120
                        onTriggered: library.searchTerm = search.text
                    }
                }
                ActionButton {
                    text: win.tr('filter.results', 'Filter Results')
                    Layout.maximumWidth: 126
                    selected: library.filters
                    onClicked: library.filters = !library.filters
                }
                ActionButton {
                    text: win.tr('settings.playlists', 'Playlists')
                    Layout.maximumWidth: 116
                    visible: win.width > 1110
                    onClicked: {
                        win.page = 'settings';
                        settingsPage.item.pane = 'playlists';
                    }
                }
                Item {
                    Layout.fillWidth: true
                }
                Choice {
                    Layout.preferredWidth: win.width < 1190 ? 98 : 148
                    values: ['title', 'type', 'source', 'added', 'updated', 'size']
                    names: ['Name', 'Type', 'Source', 'Recently added', 'Recently updated', 'Size on disk'].map((t, i) => win.tr('sort.' + (i ? values[i] : 'name'), t))
                    chosen: library.sortBy
                    onPicked: v => {
                        library.sortBy = v;
                        library.store();
                    }
                }
                Row {
                    visible: win.width > 1050
                    Repeater {
                        model: ['compact', 'medium', 'large']
                        ActionButton {
                            required property string modelData
                            required property int index
                            text: 'SML'[index]
                            implicitWidth: 30
                            selected: library.density === modelData
                            onClicked: {
                                library.density = modelData;
                                library.store();
                            }
                        }
                    }
                }
                ActionButton {
                    text: '↻'
                    tip: win.tr('common.refresh', 'Refresh')
                    onClicked: library.refresh()
                }
            }
            Flow {
                Layout.fillWidth: true
                Layout.leftMargin: 12
                Layout.rightMargin: 12
                Layout.bottomMargin: 6
                visible: library.filters
                spacing: 5
                Choice {
                    values: [''].concat(library.folders.map(f => f.id))
                    names: [win.tr('filter.all', 'All')].concat(library.folders.map(f => f.name))
                    chosen: library.folder
                    onPicked: v => {
                        library.folder = v;
                        library.store();
                    }
                }
                ActionButton {
                    id: hideFiled
                    visible: library.folders.length > 0
                    text: win.tr('folders.hideInAll', 'Hide filed wallpapers in All')
                    selected: !!win.settings.hideFolderedInAll
                    onClicked: win.cmd('saveFolders', { folders: library.folders, hide_in_all: !selected })
                }
                Repeater {
                    model: ['Scene', 'Video', 'Web', 'Live2D', 'Image', 'GIF', 'Application']
                    ActionButton {
                        required property string modelData
                        text: modelData
                        selected: !(library.prefs.typesOff || []).includes(modelData)
                        onClicked: library.toggle('typesOff', modelData)
                    }
                }
                Repeater {
                    model: ['audioOnly', 'mediaOnly', 'customizableOnly', 'hideAnime', 'withSound']
                    ActionButton {
                        required property string modelData
                        required property int index
                        text: win.tr('filter.' + ['audioResponsive', 'mediaIntegration', 'customizable', 'hideAnime', 'withSound'][index], modelData)
                        selected: !!library.prefs[modelData]
                        onClicked: library.setPref(modelData, !selected)
                    }
                }
                Repeater {
                    model: ['Everyone', 'Questionable', 'Mature']
                    ActionButton {
                        required property string modelData
                        text: modelData
                        selected: !(library.prefs.ratingsOff || []).includes(modelData)
                        onClicked: library.toggle('ratingsOff', modelData)
                    }
                }
                Choice {
                    implicitWidth: 194
                    values: ['', 'low', '1080p', '1440p', '4k', 'ultrawide', 'portrait', 'none']
                    names: [win.tr('filter.resolution', 'Resolution'), win.tr('resolution.below1080', 'Below 1080p'), '1080p', '1440p', win.tr('resolution.4kUp', '4K and higher'), win.tr('resolution.ultrawide', 'Ultrawide'), win.tr('resolution.portrait', 'Portrait'), win.tr('resolution.none', 'No fixed resolution')].map((label, i) => (library.prefs.resolutions?.includes(values[i]) ? '✓ ' : '') + label)
                    chosen: ''
                    displayText: library.prefs.resolutions?.length ? names[0] + ' · ' + library.prefs.resolutions.length : names[0]
                    onPicked: v => v ? library.toggle('resolutions', v) : library.setPref('resolutions', [])
                }
                Choice {
                    values: library.genres
                    names: values.map(t => t ? ((library.prefs.tags || []).includes(t) ? '✓ ' : '') + t : win.tr('filter.genre', 'Genre'))
                    chosen: ''
                    onPicked: v => {
                        if (v)
                            library.toggle('tags', v);
                    }
                }
                ActionButton {
                    text: win.tr('filter.reset', 'Reset')
                    onClicked: {
                        library.prefs = {};
                        library.folder = '';
                        library.store();
                    }
                }
            }
            GridView {
                id: grid
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                cacheBuffer: Math.ceil(cellHeight / 2)
                reuseItems: true
                leftMargin: 6
                topMargin: 6
                bottomMargin: 6
                property int cols: Math.max(1, Math.floor((width - 12) / ({
                        compact: 170,
                        medium: 224,
                        large: 288
                    }[library.density] || 224)))
                cellWidth: Math.floor((width - 20) / cols)
                cellHeight: Math.round((cellWidth - 12) * 9 / 16) + 12
                model: library.filtered
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ScrollBar {
                    width: 7
                }
                delegate: Item {
                    id: card
                    required property var modelData
                    required property int index
                    width: grid.cellWidth
                    height: grid.cellHeight
                    property bool ready: thumb.status === Image.Ready
                    property bool marked: modelData.key === win.selected || library.markedKeys.has(modelData.key)
                    Rectangle {
                        anchors.fill: parent
                        anchors.margins: 6
                        radius: 10
                        color: '#172030'
                        clip: true
                        Image {
                            id: thumb
                            anchors.fill: parent
                            source: win.preview(card.modelData.previewThumbUrl || card.modelData.previewUrl)
                            asynchronous: true
                            fillMode: Image.PreserveAspectCrop
                            scale: mouse.containsMouse ? 1.035 : 1
                            Behavior on scale {
                                NumberAnimation {
                                    duration: 410
                                    easing.type: Easing.OutCubic
                                }
                            }
                        }
                        Caption {
                            anchors.centerIn: parent
                            visible: thumb.status !== Image.Ready
                            subtle: true
                            text: card.modelData.wallpaperType || ''
                        }
                        Loader {
                            anchors.fill: parent
                            active: win.active && library.visible && !!card.modelData.previewIsAnimated && mouse.containsMouse
                            sourceComponent: Component {
                                AnimatedImage {
                                    source: win.preview(card.modelData.previewUrl)
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    cache: false
                                }
                            }
                        }
                        Rectangle {
                            width: parent.width
                            anchors.bottom: parent.bottom
                            height: 54
                            gradient: Gradient {
                                GradientStop {
                                    position: 0
                                    color: 'transparent'
                                }
                                GradientStop {
                                    position: 1
                                    color: '#dc080a0d'
                                }
                            }
                        }
                        Caption {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            anchors.margins: 10
                            text: card.modelData.title || ''
                            font.weight: Font.DemiBold
                        }
                        MouseArea {
                            id: mouse
                            anchors.fill: parent
                            hoverEnabled: true
                            acceptedButtons: Qt.LeftButton | Qt.RightButton
                            onClicked: e => {
                                library.choose(card.modelData, e.modifiers, e.button === Qt.RightButton);
                                if (e.button === Qt.RightButton)
                                    inspector.menu.popup();
                            }
                            onDoubleClicked: library.apply(card.modelData)
                        }
                        ActionButton {
                            visible: mouse.containsMouse || hovered || !!card.modelData.isFavorite
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: 7
                            implicitWidth: 28
                            implicitHeight: 28
                            text: card.modelData.isFavorite ? '★' : '☆'
                            onClicked: win.cmd('toggleFavorite', {
                                path: card.modelData.path
                            })
                        }
                        Caption {
                            x: 8
                            y: 6
                            visible: (win.status.playingPaths || []).includes(card.modelData.path)
                            text: '●'
                            color: win.accent
                        }
                    }
                    Rectangle {
                        anchors.fill: parent
                        anchors.margins: 4
                        radius: 11
                        color: 'transparent'
                        border.color: card.marked ? win.accent : mouse.containsMouse ? '#87ffffff' : '#17ffffff'
                        border.width: card.marked ? 2 : 1
                    }
                }
                Caption {
                    anchors.centerIn: parent
                    visible: grid.count === 0
                    text: win.tr('library.noMatchTitle', 'No wallpapers found')
                }
            }
        }
    }
    Inspector {
        id: inspector
        Layout.fillHeight: true
        Layout.preferredWidth: Math.max(305, Math.min(412, win.width * 0.26))
        marked: library.selectedSet
        onApply: library.apply(win.current)
    }
}
