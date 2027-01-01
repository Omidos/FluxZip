const assert=require("node:assert/strict");const path=require("node:path");
const {CopyQueue}=require(path.resolve(process.argv[2],"copyQueue.js"));
const {DownloadQueue}=require(path.resolve(process.argv[2],"downloadQueue.js"));
const tick=()=>new Promise(r=>setImmediate(r));
const a="a".repeat(32),b="b".repeat(32),c="c".repeat(32),d="d".repeat(32);
const make=(id,seq,phase,bytes=0,total=null)=>({id,seq,phase,bytes,total});
async function exercise(Queue,kind){
 const suffix=kind==="download"?"download":"copy";let calls=[],pending,release,hold=false,fail=false;
 const rows=new Map([[a,make(a,2,"running",5)],[b,make(b,1,"queued")],[c,make(c,4,"done",9,9)]]);
 const t=async(cmd,args)=>{calls.push([cmd,args]);if(cmd===`list_${suffix}_jobs`){assert.deepEqual(args,{});if(fail)throw Error("temporary list failure");const values=Array.from(rows.values());if(hold)return new Promise(r=>{pending=()=>r(values)});return values;}
  assert.deepEqual(Object.keys(args).sort(),["id"]);switch(cmd){case `cancel_${suffix}_job`: {const old=rows.get(args.id);const s=make(args.id,old.seq+1,"cancelled",old.bytes);rows.set(args.id,s);return s;}
  case `forget_${suffix}_job`: rows.delete(args.id);return;
  case `snapshot_${suffix}_job`:return rows.get(args.id);
  case `run_${suffix}_job`:throw Error("Recovered jobs cannot auto-start");default:throw Error(cmd);}
 };
 // A fresh singleton represents a reloaded webview with no persisted state.
 const q=new Queue(t,100000);assert.equal(q.getState().recovery,"pending");fail=true;const off=q.subscribe(()=>{});await tick();assert.equal(q.getState().recovery,"unavailable");assert.equal(q.getState().rows.length,0);fail=false;await q.refresh();assert.equal(q.getState().recovery,"ready");
 assert.deepEqual(q.getState().rows.map(r=>r.snapshot.phase),["running","queued","done"]);
 assert.equal(calls.length,2);assert(!JSON.stringify(q.getState()).includes("url"));
 if(kind==="download")assert.equal(q.getState().rows[2].receipt,null,"do not invent a lost receipt");
 else assert(q.getState().rows.every(r=>r.kind==="recovered"),"do not invent file/folder type");
 // A native dialog might complete after initial listing during reload.
 rows.set(d,make(d,1,"queued"));await q.refresh();assert(q.getState().rows.some(r=>r.snapshot.id===d));
 // A stale list overtaken by a manual terminal clear cannot resurrect it.
 hold=true;const inflight=q.refresh();await tick();assert(pending);
 if(kind==="download")await q.forget(c);else await q.action(c,"forget");
 assert(!q.getState().rows.some(r=>r.snapshot.id===c));pending();await inflight;hold=false;
 assert(!q.getState().rows.some(r=>r.snapshot.id===c));
 if(kind==="download")await q.cancel(a);else await q.action(a,"cancel");
 assert.equal(q.getState().rows.find(r=>r.snapshot.id===a).snapshot.phase,"cancelled");
 // An older native view may terminal-forget a row after reload: the next
 // successful authoritative list simply omits it, never leaves a locked ghost.
 rows.delete(a);await q.refresh();assert(!q.getState().rows.some(r=>r.snapshot.id===a));
 // Transient list failure alone is not authoritative absence.
 fail=true;await q.refresh();q.dismissAbsent(b);assert(q.getState().rows.some(r=>r.snapshot.id===b));fail=false;
 // Formerly active absent row must stay unknown until voluntarily dismissed.
 rows.delete(b);await q.refresh();const absent=q.getState().rows.find(r=>r.snapshot.id===b);assert(absent.unknown&&absent.absent);assert.equal(absent.snapshot.phase,"queued");fail=true;await q.refresh();assert.equal(q.getState().recovery,"unavailable");q.dismissAbsent(b);assert(q.getState().rows.some(r=>r.snapshot.id===b),"stale absence cannot authorize dismiss after failed list");fail=false;await q.refresh();assert.equal(q.getState().recovery,"ready");const before=calls.length;q.dismissAbsent(b);assert(!q.getState().rows.some(r=>r.snapshot.id===b));assert.equal(calls.length,before,"local dismiss cannot invoke native cancellation");
 assert(!calls.some(([cmd])=>cmd.startsWith("run_")||cmd.startsWith("pick_")));off();
}
(async()=>{await exercise(CopyQueue,"copy");await exercise(DownloadQueue,"download");console.log("PASS reload recovery of running/queued/done jobs, late picker, stale list/forget race, explicit cancel only, no automatic start or raw path.");})().catch(e=>{console.error(e);process.exitCode=1;});
