import assert from "node:assert/strict";
import {createRequire} from "node:module";
import {dirname,join} from "node:path";
import {fileURLToPath} from "node:url";
import {mkdtempSync,rmSync} from "node:fs";
import {buildSync} from "esbuild";

// Parser and source search regression coverage using only locked app dependencies.
const dir=dirname(fileURLToPath(import.meta.url));
const require=createRequire(import.meta.url);
const raw='{"Åäö":"🦊", "__proto__":{"bad":"<script>alert(1)</script>"}, "twice":1, "twice":90071992547409931234, "minus":-0, "exp":1e999, "a":[true,null,"javascript:alert(1)","https://example.invalid/a.png"], "literal":"[abc].*","search":"Ångström ångström"}';
const temp=mkdtempSync(join(dir,".json-core-test-"));
try {
 buildSync({entryPoints:[join(dir,"../src/components/json-tree.ts"),join(dir,"../src/components/source-search.ts")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,platform:"node",format:"cjs",logLevel:"silent"});
 const {parseJsonTree,MAX_JSON_NODES,MAX_JSON_DEPTH,MAX_JSON_SOURCE}=require(join(temp,"json-tree.cjs"));
 const {findSourceMatches,MAX_MATCHES}=require(join(temp,"source-search.cjs"));
 const result=parseJsonTree(raw);assert(result.ok);assert.equal(result.root.kind,"object");
 const entries=result.root.children;assert.equal(entries.find(x=>x.key==="Åäö").value.text,"🦊");
 assert.deepEqual(entries.filter(x=>x.key==="twice").map(x=>x.value.text),["1","90071992547409931234"]);
 assert.equal(entries.find(x=>x.key==="minus").value.text,"-0");
 assert.equal(entries.find(x=>x.key==="exp").value.text,"1e999");assert.equal({}.bad,undefined);
 for(const malformed of ['{"a":1,}',"[1,]","01",'"\\q"',"false true","1e+","{a:1}"])assert.equal(parseJsonTree(malformed).reason,"invalid",malformed);
 for(const valid of ["null","true","false","0","-0","1.23e-44",'"\\u00e5"',"[]","{}","\ufeff {\"a\": []} "])assert(parseJsonTree(valid).ok,valid);
 assert.equal(parseJsonTree("[".repeat(MAX_JSON_DEPTH+1)+"0"+"]".repeat(MAX_JSON_DEPTH+1)).reason,"limit");
 assert.equal(parseJsonTree("["+Array(MAX_JSON_NODES).fill("0").join(",")+"]").reason,"limit");
 assert.equal(parseJsonTree(" ".repeat(MAX_JSON_SOURCE+1)).reason,"limit");
 assert.deepEqual(findSourceMatches("x [a].* [a].*","[a].*",true).matches,[{start:2,end:7},{start:8,end:13}]);
 assert.equal(findSourceMatches("Ångström ångström","ångström",false).matches.length,2);
 assert.equal(findSourceMatches("Ångström ångström","ångström",true).matches.length,1);
 assert.equal(findSourceMatches("x".repeat(MAX_MATCHES+1),"x",true).limited,true);
 console.log("PASS JSON parser exact lexemes and limits, inert hostile text, Unicode and literal bounded source search");
} finally {
 rmSync(temp,{recursive:true,force:true});
}
