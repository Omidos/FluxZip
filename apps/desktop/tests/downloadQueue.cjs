const assert=require("node:assert/strict");const path=require("node:path");
const {DownloadQueue}=require(path.join(process.argv[2],"downloadQueue.js"));
const id="0123456789abcdef0123456789abcdef";
const sha="a".repeat(64);const calls=[];
let snapshot={id,seq:1,phase:"queued",bytes:0,total:null};
let mode="busy";let complete;
const invoke=async(command,args)=>{
 calls.push({command,args});
 if(command==="pick_download_job"){assert.deepEqual(args,{url:"https://example.invalid/synthetic-never-fetch"});return {...snapshot};}
 if(command==="list_download_jobs"){assert.deepEqual(args,{});return [snapshot];}
 assert.deepEqual(args,{id});
 if(command==="snapshot_download_job")return {...snapshot};
 if(command==="run_download_job"){if(mode==="busy")throw {code:"busy",message:"private diagnostic ignored"};return new Promise(resolve=>{complete=resolve})}
 if(command==="cancel_download_job"){snapshot={...snapshot,phase:"cancelled",seq:snapshot.seq+1};return {...snapshot}}
 if(command==="forget_download_job")return;
 throw Error("Unexpected command");
};
(async()=>{
 const q=new DownloadQueue(invoke,100000);
 await q.pick("https://example.invalid/synthetic-never-fetch");
 assert.equal(q.getState().rows[0].snapshot.phase,"queued");
 assert.equal(calls.length,1,"native confirmation never starts transfer");
 assert(!JSON.stringify(q.getState()).includes("example.invalid"),"URL not kept in UI state");
 await q.start(id);assert.equal(q.getState().rows[0].snapshot.phase,"queued");assert.equal(q.getState().rows[0].problem,"busy");
 assert.equal(calls.filter(c=>c.command==="run_download_job").length,1,"no auto retry");
 mode="success";const work=q.start(id);assert(q.getState().rows[0].starting);
 await q.start(id);assert.equal(calls.filter(c=>c.command==="run_download_job").length,2,"no duplicate start");
 snapshot={...snapshot,seq:4,phase:"verifying",bytes:3};await q.refresh();assert.equal(q.getState().rows[0].snapshot.phase,"verifying");
 snapshot={...snapshot,seq:2,phase:"queued",bytes:0};await q.refresh();assert.equal(q.getState().rows[0].snapshot.phase,"verifying","stale response does not regress");
 snapshot={...snapshot,seq:5,phase:"done",bytes:3};complete({bytes:3,sha256:sha,directorySynced:false});await work;
 assert.equal(q.getState().rows[0].snapshot.phase,"done");assert.deepEqual(q.getState().rows[0].receipt,{bytes:3,sha256:sha,directorySynced:false});
 await q.cancel(id);assert(!calls.some(c=>c.command==="cancel_download_job"),"cannot cancel completed job");
 await q.forget(id);assert.equal(q.getState().rows.length,0);assert.equal(calls.at(-1).command,"forget_download_job");
 snapshot={id,seq:1,phase:"queued",bytes:0,total:null};await q.pick("https://example.invalid/synthetic-never-fetch");
 await q.cancel(id);assert.equal(q.getState().rows[0].snapshot.phase,"cancelled");assert.equal(calls.filter(c=>c.command==="run_download_job").length,2);
 await q.forget(id);assert.equal(q.getState().rows.length,0);
 console.log("PASS explicit consent vs start, no persisted URL/path, opaque ID only, manual busy retry, duplicate/stale suppression, true receipt, cancel and forget; mock IPC only, no network.");
})().catch(error=>{console.error(error);process.exitCode=1});
