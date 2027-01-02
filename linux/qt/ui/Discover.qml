import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Tile {
    id: box
    radius: 14
    color: '#bb181b29'
    property var prefs: bridge.choices('FRustless-KDE.discover')
    readonly property var sources: ['workshop', 'wallhaven', 'nasa', 'wikimedia', 'motionbgs', 'wallsflow', 'free']
    readonly property var labels: ['Steam Workshop', 'Wallhaven', 'NASA', 'Wikimedia', 'MotionBGs', 'Wallsflow', win.tr('common.free', 'Free')]
    property string provider: sources.includes(prefs.source) ? prefs.source : 'workshop'
    function switchTo(value) {
        if (provider === value)
            return;
        provider = value;
        extra = false;
        ++win.request;
        win.discovery = {};
        run(1);
    }
    property string order: prefs.selects?.['ws-sort'] || 'trend'
    property string rating: prefs.filters?.rating || 'Everyone'
    property string type: prefs.filters?.types?.[0] || ''
    property bool extra: false
    property bool hideAnime: !!prefs.filters?.hideAnime
    property var results: provider === 'free' ? (win.snapshot.catalog || []).filter(item => item.title.toLowerCase().includes(query.text.trim().toLowerCase())) : win.discovery.items || []
    property var entry: results[list.currentIndex] || ({})
    function run(page) {
        const steam = provider === 'workshop';
        const q = {
            source: provider,
            search: query.text.trim(),
            page: page,
            sort: steam ? order : extsort.values[extsort.currentIndex],
            resolution: resolution.text.trim(),
            wallpaperType: type,
            ageRating: rating,
            requiredTags: tags.text.split(',').map(x => x.trim()).filter(x => x),
            hideAnime: hideAnime,
            request: ++win.request
        };
        bridge.saveChoices('FRustless-KDE.discover', {
            source: provider,
            filters: {
                rating: rating,
                hideAnime: hideAnime,
                types: [type]
            },
            selects: {
                'ws-sort': order
            }
        });
        if (provider !== 'free') {
            win.cmd(steam ? 'fetchWorkshop' : 'fetchExternalSource', {
                query: q
            });
            win.discovery = {};
        }
    }
    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 15
        spacing: 10
        RowLayout {
            Layout.fillWidth: true
            visible: box.width >= 1000
            Repeater {
                model: box.sources
                ActionButton {
                    required property int index
                    required property string modelData
                    Layout.fillWidth: true
                    selected: modelData === box.provider
                    text: box.labels[index]
                    onClicked: box.switchTo(modelData)
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Choice {
                visible: box.width < 1000
                values: box.sources
                names: box.labels
                chosen: box.provider
                onPicked: v => box.switchTo(v)
            }
            Field {
                id: query
                Layout.fillWidth: true
                placeholderText: box.provider === 'workshop' ? win.tr('discover.searchWorkshopPlaceholder', 'Search Workshop or paste ID') : win.local('Search', 'Поиск')
                onAccepted: box.run(1)
            }
            Choice {
                visible: box.provider === 'workshop'
                values: ['trend', 'toprated', 'mostrecent', 'totaluniquesubscribers']
                names: [win.local('Trending', 'В тренде'), win.local('Top rated', 'По оценке'), win.local('Newest', 'Новые'), win.local('Most subscribed', 'По подпискам')]
                chosen: box.order
                onPicked: v => {
                    box.order = v;
                    box.run(1);
                }
            }
            Choice {
                id: extsort
                visible: box.provider === 'wallhaven'
                values: ['toplist', 'views', 'favorites', 'date_added', 'random']
            }
            ActionButton {
                text: win.tr('filter.results', 'Filters')
                selected: box.extra
                onClicked: box.extra = !box.extra
            }
            ActionButton {
                text: win.local('Search', 'Поиск')
                primary: true
                onClicked: box.run(1)
            }
        }
        RowLayout {
            visible: box.extra
            Layout.fillWidth: true
            Choice {
                values: ['', 'Scene', 'Video', 'Web', 'Application']
                names: [win.tr('filter.all', 'All'), 'Scene', 'Video', 'Web', 'Application']
                chosen: box.type
                onPicked: v => box.type = v
            }
            Choice {
                values: ['Everyone', 'Questionable', 'Mature', 'All']
                chosen: box.rating
                onPicked: v => box.rating = v
            }
            Field {
                id: tags
                placeholderText: 'Anime, CGI…'
                Layout.fillWidth: true
            }
            Field {
                id: resolution
                visible: box.provider !== 'workshop'
                placeholderText: '1920x1080'
            }
            ActionButton {
                text: win.tr('filter.hideAnime', 'Hide anime')
                selected: box.hideAnime
                onClicked: box.hideAnime = !box.hideAnime
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            GridView {
                id: list
                Layout.fillHeight: true
                Layout.fillWidth: true
                model: box.results
                clip: true
                cellWidth: Math.floor(width / Math.max(1, Math.floor(width / 216)))
                cellHeight: Math.round(cellWidth * 9 / 16) + 10
                ScrollBar.vertical: ScrollBar {}
                delegate: Item {
                    id: card
                    required property int index
                    required property var modelData
                    width: list.cellWidth
                    height: list.cellHeight
                    Tile {
                        anchors.fill: parent
                        anchors.margins: 5
                        clip: true
                        border.color: card.GridView.isCurrentItem ? win.accent : '#24ffffff'
                        Image {
                            anchors.fill: parent
                            anchors.margins: 2
                            asynchronous: true
                            fillMode: Image.PreserveAspectCrop
                            sourceSize.width: 420
                            source: box.provider === 'free' ? card.modelData.previewDataUri || '' : win.remote(card.modelData.previewUrl)
                        }
                        Rectangle {
                            height: 36
                            width: parent.width
                            anchors.bottom: parent.bottom
                            color: '#aa0c0f1a'
                            Caption {
                                anchors.fill: parent
                                anchors.margins: 6
                                text: card.modelData.title
                            }
                        }
                        MouseArea {
                            anchors.fill: parent
                            onClicked: list.currentIndex = card.index
                        }
                    }
                }
                ActionButton {
                    anchors.centerIn: parent
                    visible: list.count === 0 && box.provider !== 'free'
                    text: win.discovery.error || win.local('Load results', 'Загрузить результаты')
                    onClicked: box.run(1)
                }
            }
            ColumnLayout {
                visible: !!box.entry.id
                Layout.preferredWidth: 318
                Layout.maximumWidth: 320
                Layout.alignment: Qt.AlignTop
                Image {
                    source: box.provider === 'free' ? box.entry.previewDataUri || '' : win.remote(box.entry.previewUrl)
                    asynchronous: true
                    Layout.fillWidth: true
                    Layout.preferredHeight: 172
                    fillMode: Image.PreserveAspectFit
                }
                Caption {
                    heading: true
                    text: box.entry.title || ''
                    Layout.fillWidth: true
                }
                ActionButton {
                    visible: box.provider === 'workshop' && !!box.entry.id
                    text: 'ID  ' + (box.entry.id || '') + '  ⧉'
                    onClicked: win.copyId(box.entry.id)
                }
                Caption {
                    subtle: true
                    text: box.entry.description || ''
                    wrapMode: Text.Wrap
                    maximumLineCount: 7
                    Layout.fillWidth: true
                }
                ActionButton {
                    Layout.fillWidth: true
                    primary: true
                    text: box.provider === 'workshop' ? 'Steam Workshop' : box.provider === 'wallsflow' ? 'Wallsflow ↗' : win.tr('common.add', 'Add')
                    onClicked: {
                        if (box.provider === 'workshop')
                            win.cmd('openSteamWorkshop', {
                                id: box.entry.id
                            });
                        else if (box.provider === 'wallsflow') {
                            if (/^https:\/\/(www\.)?wallsflow\.com\//i.test(box.entry.sourceUrl))
                                win.cmd('openExternalUrl', {
                                    url: box.entry.sourceUrl
                                });
                        } else if (box.provider === 'free')
                            win.cmd('installCatalogItem', {
                                id: box.entry.id,
                                apply: false
                            });
                        else
                            win.cmd('downloadExternalWallpaper', {
                                item: box.entry,
                                apply: false
                            });
                    }
                }
                ActionButton {
                    Layout.fillWidth: true
                    visible: box.provider !== 'wallsflow'
                    text: box.provider === 'workshop' ? win.local('Open in browser', 'Открыть в браузере') : win.local('Try on desktop', 'Попробовать')
                    onClicked: {
                        if (box.provider === 'workshop')
                            win.cmd('openSteamWorkshopBrowser', {
                                id: box.entry.id
                            });
                        else if (box.provider === 'free')
                            win.cmd('tryCatalogItem', {
                                id: box.entry.id
                            });
                        else
                            win.cmd('tryExternalWallpaper', {
                                item: box.entry
                            });
                    }
                }
                Caption {
                    Layout.fillWidth: true
                    text: win.progress.message || ''
                }
            }
        }
        RowLayout {
            visible: box.provider !== 'free'
            Layout.alignment: Qt.AlignHCenter
            ActionButton {
                text: '‹'
                enabled: win.discovery.page > 1
                onClicked: box.run(win.discovery.page - 1)
            }
            Caption {
                text: (win.discovery.page || 1) + ' / ' + (win.discovery.totalPages || 1)
            }
            ActionButton {
                text: '›'
                enabled: win.discovery.page < win.discovery.totalPages
                onClicked: box.run(win.discovery.page + 1)
            }
        }
    }
}
