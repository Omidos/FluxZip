#!/usr/bin/env python3
"""32 MiB seeded ZIP comparison. Usage: python3 flux-benchmark.py /path/fluxzip /path/7zz"""
import hashlib,json,os,platform,random,statistics,subprocess,sys,tempfile,time
from pathlib import Path
flux,seven = (str(Path(value).resolve()) for value in sys.argv[1:3])
tools={"FluxZip":([flux,"compress","data","-o","result.zip","--level","6"],[flux,"extract","result.zip","-d","out"]),"7-Zip 26.06":([seven,"a","-tzip","-mx=6","result.zip","data"],[seven,"x","result.zip","-oout"]),"Info-ZIP":(["zip","-6","-qr","result.zip","data"],["unzip","-q","result.zip","-d","out"])}
values={label:[] for label in tools}
with tempfile.TemporaryDirectory() as work:
    work=Path(work); fixture=work/"fixture"; fixture.mkdir()
    rng=random.Random(2026)
    for i in range(32): (fixture/f"{i:02}.bin").write_bytes(rng.randbytes(524288)+b"abcdefgh"*65536)
    source_hash={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in fixture.iterdir()}
    source_bytes=sum(p.stat().st_size for p in fixture.iterdir())
    for run in range(4):
        order=list(tools); order=order[run%3:]+order[:run%3]
        for label in order:
            with tempfile.TemporaryDirectory(dir=work) as trial:
                trial=Path(trial); data=trial/"data"; data.mkdir()
                for src in fixture.iterdir(): os.link(src,data/src.name)
                elapsed=[]
                for cmd in tools[label]:
                    start=time.perf_counter(); subprocess.run(cmd,cwd=trial,check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); elapsed.append(time.perf_counter()-start)
                actual={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in (trial/"out/data").iterdir()}; assert actual==source_hash,label
                if run: values[label].append([*elapsed,(trial/"result.zip").stat().st_size])
print(json.dumps({"hardware":{"cpu":next((line.split(':',1)[1].strip() for line in Path('/proc/cpuinfo').read_text().splitlines() if line.startswith('model name')),'unknown'),"logical_cores":len(os.sched_getaffinity(0)),"os":platform.platform()},"source_bytes":source_bytes,"seed":2026,"files":32,"format":"ZIP, Deflate level 6 (each implementation's own level; size varies)","run_count":3,"warmup_count":1,"verified_sha256_all":True,"results":{key:{"compress_ms":round(statistics.median(x[0] for x in rows)*1000,1),"extract_ms":round(statistics.median(x[1] for x in rows)*1000,1),"archive_bytes":round(statistics.median(x[2] for x in rows)),"samples":rows} for key,rows in values.items()}},indent=2))
