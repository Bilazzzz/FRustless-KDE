#!/usr/bin/env python3
"""Run a fixture-only Qt Quick manager on Wayland, without a browser or real library."""
import io
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from PIL import Image


def test(host, temp):
    buf = io.BytesIO()
    Image.new('RGB', (384, 216), (20, 35, 144)).save(buf, format='JPEG')
    thumb = buf.getvalue()
    settings = dict(language='ru', onboardingCompleted=True, displayMode='per_monitor',
                    graphicsApi='vulkan', sceneAa='off', qualityPreset='high', targetFps=24,
                    masterVolume=80,renderScalePercent=100,particleDensityPercent=100,bloomEnabled=True,reflectionsEnabled=True,ssaoEnabled=True,shadowQuality="high",startAtLogin=True, pauseOnFullscreen=True, pauseOnMaximized=True,
                    pauseOnBattery=False, pauseFreeMemory=False, muteOnOtherAudio=False, playlistIntervalMinutes=10, playlistFavoritesOnly=False, playlistShuffle=False, playlistChangeOnStart=False, closeToTray=True, checkForUpdates=True, allowWebRedirects=False, allowWebPointerInput=False, globalHotkeysEnabled=False, extraLibraryDirs=[], highPerfGpu=True, pauseOnBatterySaver=False,
                    muted=False, libraryFolders=[dict(id='group',name='Group',items=['4'])], hideFolderedInAll=False, playlists=[], shortcuts=[], appRules=[],
                    music={'sourceFilter':'all','visualizerEnabled':True,'visualizerStyle':'bars','backdropStyle':'blur','showAlbumArt':True,'showTrackInfo':True,'showProgress':True,'backgroundOpacity':100,'excludeBrowsers':False,'backgroundBrightness': 60, 'backgroundBlur': 25, 'showControls': True})
    rows = [dict(key=f't{i}', path=f'/tiles/{i}', normKey=str(i), title=f'Tile {i:03}',
                 id=str(i), updatedAt=0, wallpaperType='Scene', isFavorite=(i%2 == 0), tags=['Nature'],
                 previewThumbUrl=f'frameui://localhost/preview/t{i}?mode=thumb&v=1',
                 properties=[dict(key='test', propType='slider', label='Test', defaultValue=0.35, max=1, step=.01)],
                 overrides={}, playbackSpeed=1, pitch=1, alignment='cover') for i in range(512)]
    rows[60]['id']='90001234'
    rows[61]['id']='900012345'
    snap = dict(library=rows, status=dict(workerCount=1, activePath='/tiles/2',resources=dict(cpuPct=3,ramMib=182,decoderPct=9,processes=2,total=dict(cpuPct=4,ramMib=305,processes=4))), settings=settings,
                appVersion='test', monitors=[dict(label="Left",deviceName="DP-2",x=-1280,y=-50,mapWidth=1280,mapHeight=720,dpiPercent=100,width=1280,height=720),dict(label='HDMI', deviceName='HDMI', x=0,y=0,mapWidth=1920,mapHeight=1080, dpiPercent=100,width=1920,height=1080)])
    actions = iter(['installed','lib:end','lib:start','lib:filter','lib:clear','lib:range','lib:workshop','lib:hide','lib:clear','lib:details','lib:detailsReset','favorites','discover','music','youtube','yt:missing','yt:live','yt:file','displays','settings','pane:playback','pane:system','pane:playlists','pane:quality','testSave','wizard','dismiss','installed','lib:copy','lib:apply'])
    proc = subprocess.Popen([host], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            env={**os.environ, 'QT_QPA_PLATFORM':'wayland','FRUSTLESS_TEST_COPY':'1'})
    def send(obj, data=b''):
        proc.stdin.write(json.dumps(obj).encode()+b'\n'+data)
        proc.stdin.flush()
    signal.alarm(36)
    try:
        send({'init':dict(manager=True, native=True, storage=str(Path(temp)/'ui-qt'),title='FRustless-KDE · Qt Quick test')})
        requested=set()
        measured={k:set() for k in ['sound','size','resolution']}
        grouped=hidden=applied=saved=playlists=copied=download=False
        for line in proc.stdout:
            m=json.loads(line)
            if 'copied' in m:
                copied=m['copied']
                assert copied in {row['id'] for row in rows}
                continue
            if 'resource' in m:
                assert m['url'].startswith('frameui://localhost/preview/')
                requested.add(m['url'])
                send(dict(resource=m['resource'],mime='image/jpeg',ok=True,size=len(thumb)),thumb)
                continue
            if 'ipc' not in m: continue
            packet=json.loads(m['ipc'])
            cmd=packet['cmd']
            if cmd=='bootstrap':
                send(dict(event='ReceiveState',data=json.dumps(snap)))
            elif cmd=='inspectLibrary':
                field, indices = packet['field'], packet['indices']
                assert action=='lib:details' and 0<len(indices)<=32
                assert measured[field].isdisjoint(indices)
                measured[field].update(indices)
                data=[]
                for i in indices:
                    result={'resolution':[3840,2160] if i%2 else [1080,1920],
                            'sound':i%3==0, 'size':1000000*i}[field]
                    data.append((rows[i]['path'],0,result))
                send(dict(event='LibraryDetails',data=json.dumps(dict(field=field,rows=data))))
                continue
            elif cmd=='saveSettings':
                assert packet['render_scale_percent']==75 and packet['particle_density_percent']==75, packet
                assert packet['graphics_api']=='opengl' and packet['scene_aa']=='msaa4x'
                assert packet['target_fps']==60 and packet['master_volume']==80
                assert packet['pause_on_fullscreen'] and packet['pause_on_maximized']
                saved=True
                continue
            elif cmd=='saveFolders':
                items=packet['folders'][0]['items']
                if action=='lib:range':
                    assert sorted(items)==['2','3','4','5','6'], packet
                    grouped=True
                else:
                    assert action=='lib:hide' and packet['hide_in_all'] and items==['4'], packet
                    hidden=True
                continue
            elif cmd=='savePlaylists':
                assert packet['shuffle'] and packet['playlists']==[]
                playlists=True
                continue
            elif cmd=='downloadYouTubeWallpaper':
                assert action=='yt:file' and packet['quality']=='1080p' and not packet['include_audio']
                assert packet['apply'] and packet['url']=='https://youtu.be/00000000000'
                download=True
                continue
            elif cmd=='applyWallpaper':
                assert packet['save_default'] and packet['monitor_key']=='default'
                assert packet['path']==next(w['path'] for w in rows if w['id']==copied)
                applied=True
                continue
            elif cmd=='testReport':
                metrics=packet.pop('metrics')
                assert 'DEC 9.0%' in metrics and 'RAM 305.0 MiB' in metrics and 'GPU —' in metrics
                print(action,packet,flush=True)
                assert packet['ready'] and packet['lang']=='ru'
                if action=='lib:range':assert packet['library'][6:]==[5,'t4']
                if action=='lib:workshop':assert packet['library'][0]==1 and packet['library'][6:]==[0,'t60']
                if action=='lib:details':
                    assert all(len(v)==512 for v in measured.values()), [len(v) for v in measured.values()]
                    assert packet['library'][0]==85 and packet['library'][7]=='t507',packet
                if action=='lib:detailsReset':assert packet['library'][0]==512
                if action.startswith('yt:'):
                    assert packet['yt'][:2]==[action!='yt:missing',action=='yt:file']
                if action.startswith('pane:'): assert packet['pane']==action[5:]
                if action in ('installed','favorites','lib:filter','lib:clear','lib:end','lib:start'):
                    assert packet['library'][0]=={'favorites':256,'lib:filter':1}.get(action,512)
                    assert packet['library'][1], 'missing preview'
                if action in ('installed','favorites'):
                    assert packet['page']==action
                if len(sys.argv)>2:send(dict(test='',grab=str(Path(sys.argv[2])/(action+'.png'))))
            else:continue
            action=next(actions,None)
            if action is None:
                assert 4<len(requested)<160 and applied and saved and playlists and download and copied and grouped and hidden
                print('PASS: virtual grid, native tabs, settings, setup, copy ID, apply,',len(requested),'unique images')
                return
            if action.startswith('yt:'):
                send(dict(event='YouTubeStatus',data=json.dumps(dict(ytdlpInstalled=action!='yt:missing',ffmpegInstalled=True,libmpvAvailable=True))))
                if action!='yt:missing':
                    send(dict(event='YouTubePreview',data=json.dumps(dict(preview=dict(title='Demo',channel='Test',durationSecs=80,maxHeight=1080,isLive=action=='yt:live')))))
            send(dict(test=action))
        raise RuntimeError('closed before finishing')
    finally:
        signal.alarm(0)
        proc.stdin.close()
        try:proc.wait(timeout=4)
        except subprocess.TimeoutExpired:proc.kill();proc.wait()


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as profile:
        test(sys.argv[1],profile)
