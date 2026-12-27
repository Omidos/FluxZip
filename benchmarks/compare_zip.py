"""Reproduce the ZIP reference card. Requires Linux, release CLI, 7za, zip and unzip."""
import os, random, statistics, subprocess, sys, tempfile, time
from pathlib import Path
flux = str(Path(sys.argv[1]).resolve())
tools = {
    "FluxZip": ([flux, "compress", "-o", "result.zip", "data"], [flux, "extract", "result.zip", "-d", "out"]),
    "p7zip": (["7za","a","-tzip","-mx=6","result.zip","data"],["7za","x","result.zip","-oout"]),
    "Info-ZIP": (["zip","-6","-qr","result.zip","data"],["unzip","-q","result.zip","-d","out"])
}
times = {name:[[],[]] for name in tools}
with tempfile.TemporaryDirectory() as work:
    os.chdir(work)
    rng = random.Random(2026)
    Path("data").mkdir()
    for i in range(32):
        Path(f"data/{i}.bin").write_bytes(rng.randbytes(524288) + b"abcdefgh"*65536)
    for run in range(6):
        order=list(tools)
        for name in order[run%3:]+order[:run%3]:
            with tempfile.TemporaryDirectory(dir=".") as trial:
                os.chdir(trial)
                Path("data").mkdir()
                for f in Path("../data").iterdir():
                    os.link(f,Path("data")/f.name)
                for k,cmd in enumerate(tools[name]):
                    start=time.perf_counter()
                    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                    elapsed=time.perf_counter()-start
                    if run: times[name][k].append(elapsed)
                for f in Path("data").iterdir():
                    assert f.read_bytes()==(Path("out")/f).read_bytes()
                os.chdir("..")
    for name,pair in times.items():
        print(name, *(round(statistics.median(t)*1000) for t in pair))
