import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { buildSync } from "esbuild";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
const dir=dirname(fileURLToPath(import.meta.url));const temp=mkdtempSync(join(dir,".sqlite-test-"));
try {
  buildSync({entryPoints:[join(dir,"../src/components/SqlitePreview.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"},logLevel:"silent"});
  const {SqliteRows,SqlitePreview}=createRequire(import.meta.url)(join(temp,"SqlitePreview.cjs"));
  const columns=["Åsa", "<img src=x onerror=alert(1)>","BLOB","NULL","Exact integer"];
  const page={tables:["test"],selectedTable:"test",columns,rows:[[
    {kind:"text",value:"Sverige åäö 🧭",truncated:false},
    {kind:"text",value:"<script>alert(1)</script>",truncated:true},
    {kind:"blob",value:"23",truncated:false},
    {kind:"null",value:"",truncated:false},
    {kind:"integer",value:"9223372036854775807",truncated:false}
  ]],offset:25,pageSize:25,hasMore:false,tableLimitReached:false,columnsTruncated:false};
  const markup=renderToStaticMarkup(React.createElement(SqliteRows,{page,sv:true}));
  assert.match(markup,/<th scope="row">26<\/th>/);
  assert.match(markup,/Sverige åäö 🧭/);
  assert.match(markup,/&lt;img src=x onerror=alert\(1\)&gt;/);
  assert.match(markup,/&lt;script&gt;alert\(1\)&lt;\/script&gt; …/);
  assert.match(markup,/BLOB · 23 byte/);
  assert.match(markup,/>NULL<\/td>/);
  assert.match(markup,/9223372036854775807/);
  assert.doesNotMatch(markup,/<(?:img|script|iframe|a)\b/i);
  const empty=renderToStaticMarkup(React.createElement(SqliteRows,{page:{...page,columns:[],rows:[]},sv:false}));
  assert.match(empty,/No supported table or column/);
  const initial=renderToStaticMarkup(React.createElement(SqlitePreview,{bytes:[],sv:true}));
  assert.match(initial,/Skrivskyddad ögonblicksbild/);
  assert.match(initial,/WAL-filer, vyer och virtuella tabeller förhandsvisas inte/);
  assert.match(initial,/Läser ögonblicksbild/);
  console.log("PASS SQLite React table rendering: Unicode, page offsets, null/blob/integer exactness, hostile cell/header escaping, honest loading/scope.");
} finally {rmSync(temp,{recursive:true,force:true});}
