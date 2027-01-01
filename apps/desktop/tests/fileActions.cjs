const assert=require("node:assert/strict");
const {quickTarget,menuSelection}=require(require("node:path").resolve(process.argv[2],"components/fileActions.js"));
const row=(name,dir="/tmp/")=>({name,path:dir+name});
const x=row("Bilder"),z=row("Bilder.zip");
assert.equal(quickTarget(x,false,[x,z]),"/tmp/Bilder (1).zip");
assert.equal(quickTarget(z,true,[x,z]),"/tmp/Bilder (1)");
assert.equal(quickTarget(row("A.tar.zst","C:\\work\\"),true,[]),"C:\\work\\A");
assert.equal(quickTarget(row("..zip"),true,[]),"/tmp/Extracted");
assert.equal(quickTarget(row("Å.zip"),true,[row("å")]),"/tmp/Å (1)");
assert.equal(quickTarget(row("a/b.zip"),true,[]),null);
assert.deepEqual(menuSelection(x,[z,x]),[z.path,x.path]);
assert.deepEqual(menuSelection(x,[z]),[x.path]);
console.log("8 assertions passed")