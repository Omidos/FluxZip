#!/usr/bin/env python3
"""Deterministic, synthetic fixtures. Never reads the user's files."""
import argparse, csv, hashlib, json, random
from pathlib import Path
MIB=1024**2
def write_file(path, chunks):
    h=hashlib.sha256(); size=0
    with path.open('xb') as f:
        for chunk in chunks:
            f.write(chunk); h.update(chunk); size+=len(chunk)
    return size,h.hexdigest()
def chunks(rng,n,kind):
    pattern=(b"FluxZip synthetic record, field, value, sample.\n"*24000)[:MIB]
    for i in range((n+MIB-1)//MIB):
        size=min(MIB,n-i*MIB)
        if kind=="random" or (kind=="mixed" and i%2):
            yield rng.randbytes(size)
        else:
            yield (pattern*((size+len(pattern)-1)//len(pattern)))[:size]
def main():
    p=argparse.ArgumentParser()
    p.add_argument("output",type=Path)
    p.add_argument("--seed",type=int,default=20261228)
    p.add_argument("--large-mib",type=int,default=5120)
    p.add_argument("--small-count",type=int,default=10000)
    p.add_argument("--entropy-mib",type=int,default=256)
    a=p.parse_args()
    if min(a.large_mib,a.small_count,a.entropy_mib)<1:p.error("positive fixture sizes required")
    a.output.mkdir(parents=True,exist_ok=False)
    rng=random.Random(a.seed)
    rows=[]
    def add(rel,n,kind):
        path=a.output/rel; path.parent.mkdir(parents=True,exist_ok=True)
        size,digest=write_file(path,chunks(rng,n,kind))
        rows.append((rel,size,digest))
    add("A/large-mixed.bin",a.large_mib*MIB,"mixed")
    (a.output/"B"/"tom mapp").mkdir(parents=True)
    for i in range(a.small_count):
        n=(0,64,1024,8192,65536,262144)[i%6]
        add(f"B/mapp-{i//100:04}/rapport-åäö-{i:05}.dat",n,"random" if i%3==0 else "text")
    add("C/high-entropy.bin",a.entropy_mib*MIB,"random")
    with (a.output/"SHA256.csv").open("x",encoding="utf-8",newline="") as out:
        w=csv.writer(out);w.writerow(["path","bytes","sha256"]);w.writerows(rows)
    (a.output/"fixture.json").write_text(json.dumps({"generator":1,"seed":a.seed,"largeMiB":a.large_mib,"smallCount":a.small_count,"entropyMiB":a.entropy_mib,"files":len(rows),"bytes":sum(r[1] for r in rows),"emptyDirectories":["B/tom mapp"]},indent=2),encoding="utf-8")
if __name__=="__main__":main()
