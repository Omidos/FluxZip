const assert=require("node:assert/strict");
const path=require("node:path");
const {CopyQueue}=require(path.resolve(process.argv[2],"copyQueue.js"));
const tick=()=>new Promise(r=>setImmediate(r));
const a="a".repeat(32),b="b".repeat(32);
const states=new Map(),calls=[];
let next=a, failStatus=false, blockRun=true, runResolve;
const make=(id,seq,phase,bytes=0,total=null)=>({id,seq,phase,bytes,total});
const transport=async(command,args)=>{
  calls.push([command,args]);
  switch(command){
    case "list_copy_jobs": if(failStatus)throw new Error("Offline");return Array.from(states.values());
    case "pick_copy_job": if(next===null)return null;states.set(next,make(next,0,"queued"));return states.get(next);
    case "run_copy_job": if(blockRun){const id=args.id;if(id===a){states.set(id,make(id,1,"running",12));return new Promise(r=>{runResolve=r;});}throw {code:"busy",message:"Busy"};}
      states.set(args.id,make(args.id,1,"done",30,30));return "/fixture/copy";
    case "snapshot_copy_job": if(failStatus)throw new Error("Offline");return states.get(args.id);
    case "pause_copy_job": {const s=states.get(args.id);const updated=make(args.id,s.seq+1,args.paused?"paused":"running",s.bytes);states.set(args.id,updated);return updated;}
    case "cancel_copy_job": {const s=states.get(args.id);const updated=make(args.id,s.seq+1,"cancelled",s.bytes);states.set(args.id,updated);return updated;}
    case "forget_copy_job": states.delete(args.id);return;
    default:throw new Error("Unknown IPC");
  }
};
(async()=>{
  const q=new CopyQueue(transport,100000);
  const off=q.subscribe(()=>{});
  await q.pick("file");await tick();
  assert.equal(q.getState().rows.length,1);
  assert.deepEqual(calls[0],["list_copy_jobs",{}]);assert.deepEqual(calls[1],["pick_copy_job",{kind:"file"}]);
  await q.refresh();assert.equal(q.getState().rows[0].snapshot.bytes,12);
  await q.action(a,"pause");assert.equal(q.getState().rows[0].snapshot.phase,"paused");
  await q.action(a,"resume");assert.equal(q.getState().rows[0].snapshot.phase,"running");
  await q.action(a,"forget");assert.equal(q.getState().rows.length,1);
  next=b;await q.pick("folder");await tick();await tick();
  assert.equal(q.getState().rows[1].snapshot.phase,"queued");
  assert.match(q.getState().rows[1].error,/Busy/);
  failStatus=true;await q.refresh();assert.equal(q.getState().rows[0].unknown,true);
  const previous=calls.length;await q.action(a,"cancel");assert.equal(calls.length,previous);
  failStatus=false;await q.refresh();assert.equal(q.getState().rows[0].unknown,false);
  await q.action(a,"cancel");assert.equal(q.getState().rows[0].snapshot.phase,"cancelled");
  runResolve(null);await tick();await q.action(a,"forget");assert.equal(q.getState().rows.length,1);
  blockRun=false;await q.start(b);assert.equal(q.getState().rows[0].snapshot.phase,"done");
  assert.equal(q.getState().rows[0].snapshot.bytes,30);
  await q.action(b,"forget");assert.equal(q.getState().rows.length,0);
  next=null;await q.pick("folder");assert.equal(q.getState().rows.length,0);
  for(const [command,args] of calls)assert.deepEqual(Object.keys(args).sort(),command==="list_copy_jobs"?[]:command==="pick_copy_job"?["kind"]:command==="pause_copy_job"?["id","paused"]:["id"]);
  off();
  let pendingPoll;
  const race=new CopyQueue(async(command,args)=>{
    if(command==="pick_copy_job")return make(a,0,"queued");
    if(command==="run_copy_job")return new Promise(()=>{});
    if(command==="list_copy_jobs")return new Promise(r=>{pendingPoll=r;});
    if(command==="cancel_copy_job")return make(a,3,"cancelled");
    throw Error(command);
  },100000);
  await race.pick("file");
  const poll=race.refresh();await tick();
  await race.action(a,"cancel");pendingPoll([make(a,1,"running",3)]);await poll;
  assert.equal(race.getState().rows[0].snapshot.phase,"cancelled");
  console.log("copy queue contract fixtures passed: native picker, scoped IDs, snapshot display, pause/resume/cancel, busy retry, unknown status, terminal forget, stale poll and no raw path arguments");
})().catch(e=>{console.error(e);process.exitCode=1;});
