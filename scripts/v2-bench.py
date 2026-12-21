from pathlib import Path
import time,os,tempfile,sys,subprocess,statistics,json
import win32pdh as pdh,psutil
base=Path('release/v2').resolve()
def gpu(pids):
    q=pdh.OpenQuery()
    try:
        cs=[pdh.AddEnglishCounter(q,r'\GPU Process Memory(*)'+chr(92)+k) for k in ['Dedicated Usage','Shared Usage']]
        pdh.CollectQueryData(q)
        result=[]
        for c in cs:
            vals=pdh.GetFormattedCounterArray(c,pdh.PDH_FMT_DOUBLE)
            entries=[v for key,v in vals.items() if any(key.lower().startswith('pid_'+str(pid)+'_') for pid in pids)]
            result.append(round(sum(entries)/2**20,2) if entries else None)
        return result
    except Exception as e:
        print(str(e)[:140],flush=True)
        return [None,None]
    finally:
        pdh.CloseQuery(q)

def run(old):
    folder=Path(tempfile.mkdtemp(dir=base,prefix='profile-'))
    start=time.monotonic()
    child=subprocess.Popen(['node_modules/electron/dist/electron.exe','scripts/v2-bench.mjs','--no-lcu'],env=dict(os.environ,V2_TEST_PROFILE=str(folder),V2_BASE=str(old)))
    root=psutil.Process(child.pid)
    rows={}
    def tree():return [root,*root.children(recursive=True)]
    def clock():return {p.pid:sum(p.cpu_times()[:2]) for p in tree()}
    for stage in ['startup','idle','draw','tray','restore','sync','game','offline',*['cycle'+str(i) for i in range(1,21)],'end']:
        deadline=time.monotonic()+38
        while not (folder/stage).exists():
            if (folder/'failed').exists():raise RuntimeError((folder/'failed').read_text())
            if child.poll()!=None or time.monotonic()>deadline:raise RuntimeError(stage)
            time.sleep(.02)
        time.sleep(.01)
        extra=json.loads((folder/stage).read_text())
        if stage=='startup':extra['ms']=(time.monotonic()-start)*1000
        cycle=stage.startswith('cycle')
        if stage!='startup':time.sleep(.55 if cycle else 1.5)
        if 'renderer' in extra:
            for _ in range(50):
                if old or extra['renderer'] not in clock():break
                time.sleep(.05)
            assert (extra.pop('renderer') in clock())==bool(old)
        a=clock()
        t=time.monotonic()
        points=[]
        for _ in range(2 if cycle else 6):
            mem=[p.memory_full_info() for p in tree()]
            points.append([len(mem),*[sum(getattr(m,k) for m in mem)/2**20 for k in ['uss','private','rss']]])
            time.sleep(.1 if cycle else .3)
        b=clock()
        cpu=sum(b[k]-a[k] for k in a.keys()&b.keys())*1000
        seconds=time.monotonic()-t
        row=dict(**extra,cpuMs=cpu,pct=cpu/10/seconds)
        for j,key in enumerate(['processes','uss','commit','rss']):row[key]=statistics.median(pt[j] for pt in points)
        row['dedicated'],row['shared']=gpu(b)
        rows[stage]=row
        print(old,stage,round(row['uss'],1),flush=True)
        ids=tree()
        (folder/(stage+'.go')).touch()
    assert child.wait(timeout=10)==0
    time.sleep(.5)
    assert not any(p.is_running() for p in ids)
    return rows
for key in sys.argv[1:]:
    (base/(key+'.json')).write_text(json.dumps(run(int(key.startswith('base'))),indent=2))
