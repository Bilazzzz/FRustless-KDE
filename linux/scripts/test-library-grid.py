#!/usr/bin/env python3
"""Run in a test compositor. Requires PyGObject, Gtk3, WebKit2 4.1 and Pillow."""
from pathlib import Path
from tempfile import TemporaryDirectory

import gi
from PIL import Image

gi.require_version('Gtk', '3.0')
gi.require_version('WebKit2', '4.1')
from gi.repository import GLib, Gtk, WebKit2

# Use the real document and styles. No real manager, IPC, user library or network requests.
TEST = r'''
(async () => {
    const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
    const grid = document.getElementById('grid-scroll');
    const search = document.getElementById('search-input');
    const messages = [];
    window.ipc = {postMessage(raw) {messages.push(JSON.parse(raw));}};
    const populate = (n, hideWePresets = false) => window.__frameReceiveState({
        settings: {hideWePresets, platform:'linux', language:'en', targetFps:30, extraLibraryDirs:[], masterVolume:100},
        library: Array.from({length:n}, (_, i) => ({
            title:'Tile '+String(i).padStart(3,'0'), key:'t'+i, id:String(i), wallpaperType:'Scene',
            previewThumbUrl: new URL(i+'.jpg', 'FIXTURE_ROOT/').href,
            isFavorite:false, normKey:'/tiles/'+i, path:'/tiles/'+i, properties:[]
        }))
    });
    const filter = q => {
        search.value = q;
        search.dispatchEvent(new Event('input', {bubbles:true}));
    };
    async function check(count) {
        for (let attempt=0; attempt<40; attempt++) {
            await sleep(50);
            const cards = [...document.querySelectorAll('#wallpaper-grid .wp-card')];
            const b = grid.getBoundingClientRect();
            const visible = cards.filter(card => {
                const r = card.getBoundingClientRect();
                return r.top < b.bottom-2 && r.bottom > b.top+2;
            });
            const correct = visible.every(card => {
                const img = card.querySelector('img');
                return img && img.complete && img.naturalWidth===384 && img.src===card._wpData.previewThumbUrl;
            });
            if (cards.length===count && visible.length && correct &&
                cards.filter(c => c.querySelector('img')).length < 100) return;
        }
        throw new Error('wrong thumbnail, missing card or too many images for count '+count);
    }
    populate(512);
    await check(512);
    // Exercise two overlapping transitions. The current backdrop must retain
    // the right image, the faded layer must release it, and scaling a small
    // filter surface must still cover the whole overscan rect.
    const active = i => window.__frameReceiveStatus({
        workerCount: 1, activePath: '/tiles/'+i, playingPaths: ['/tiles/'+i], state:'running'
    });
    active(0); await sleep(150); active(1); await sleep(150); active(2);
    await sleep(950);
    const shown = document.querySelector('#app-backdrop .is-on');
    const hidden = document.querySelector('#app-backdrop i:not(.is-on)');
    if (!shown || !shown.style.backgroundImage.includes('/2.jpg') || !hidden ||
        hidden.style.backgroundImage) throw Error('backdrop image lifetime');
    const rect = shown.getBoundingClientRect();
    if (Math.abs(rect.left+80)>1 || Math.abs(rect.top+80)>1 ||
        Math.abs(rect.right-innerWidth-80)>1 || Math.abs(rect.bottom-innerHeight-80)>1)
        throw Error('backdrop coverage');
    const metrics = document.getElementById('worker-resources');
    const push = (workerCount, resources) => window.__frameReceiveStatus({
        workerCount, resources, state:workerCount?'running':'stopped', playingPaths:[]
    });
    push(2, {cpuPct:125.25, gpuPct:0, ramMib:89.25, vramMib:null});
    const values = [...metrics.querySelectorAll('b')].map(node=>node.textContent).join('/');
    if (values!=='125.3%/0.0%/89.3 MiB/—' || !metrics.offsetWidth ||
        metrics.getBoundingClientRect().right > window.innerWidth) throw Error('invalid status: '+values);
    push(1, null);
    if ([...metrics.querySelectorAll('b')].some(el=>el.textContent!=='—')) throw Error('stale sample');
    push(0, null);
    if (metrics.offsetWidth) throw Error('stopped resources still visible');
    for (let i=1;i<=20;i++) {
        grid.scrollTop = grid.scrollHeight*i/20;
        await check(512);
    }
    grid.scrollTop = 0;
    await check(512);
    filter('Tile 501'); await check(1);
    filter(''); await check(512);
    const builtins = document.getElementById('set-hide-we-presets');
    if (builtins.checked) throw Error('unexpected hidden built-ins');
    builtins.click();
    if (!messages.some(m => m.cmd === 'hideWePresets' && m.hide === true))
        throw Error('no hideWePresets request');
    populate(12, true); await check(12);
    if (!builtins.checked) throw Error('lost built-in selection');
    populate(512); await check(512);
    if (builtins.checked) throw Error('failed to restore built-ins');
    document.title = 'GRID_OK';
})().catch(error => document.title='GRID_ERROR '+error.message);
'''


def main():
    WebKit2.WebContext.get_default().set_cache_model(WebKit2.CacheModel.DOCUMENT_VIEWER)
    view = WebKit2.WebView()
    window = Gtk.Window()
    window.set_default_size(1200, 800)
    window.add(view)
    window.show_all()
    with TemporaryDirectory() as root:
        for i in range(512):
            Image.new('RGB', (384, 216), (i % 256, i // 2, 255-i % 256)).save(Path(root) / f'{i}.jpg')
        script = TEST.replace('FIXTURE_ROOT', Path(root).as_uri())

        def loaded(web, event):
            if event == WebKit2.LoadEvent.FINISHED:
                web.evaluate_javascript(script, -1, None, None, None, None, None)

        def result(web, _prop):
            if (web.get_title() or '').startswith('GRID_'):
                Gtk.main_quit()

        view.connect('load-changed', loaded)
        view.connect('notify::title', result)
        view.load_uri((Path(__file__).resolve().parents[2] / 'crates/ui/assets/index.html').as_uri())
        GLib.timeout_add_seconds(30, Gtk.main_quit)
        Gtk.main()
        if view.get_title() != 'GRID_OK':
            raise SystemExit(f'Library grid failed or timed out: {view.get_title()}')
        print('PASS: worker metrics, library grid, scrolling, filtering and replacement')


if __name__ == '__main__':
    main()
