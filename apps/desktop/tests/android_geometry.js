(() => {
  const root=Array.from(document.querySelectorAll('dialog[open]')).at(-1)||document.querySelector('.android');
  const dim=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height].map(n=>Math.round(n*10)/10)};
  const visible=e=>e&&e.getClientRects().length&&getComputedStyle(e).visibility==='visible'&&getComputedStyle(e).display!=='none';
  const bounds=r=>({x:r.x,y:r.y,right:r.right,bottom:r.bottom,width:r.width,height:r.height});
  const isFull=r=>r.width>0&&r.height>0&&r.x>=-.5&&r.y>=-.5&&r.right<=innerWidth+.5&&r.bottom<=innerHeight+.5;
  const intersect=(a,b)=>Math.max(0,Math.min(a.right,b.right)-Math.max(a.x,b.x))>1&&Math.max(0,Math.min(a.bottom,b.bottom)-Math.max(a.y,b.y))>1;
  const within=(a,b)=>a.x>=b.x-1&&a.y>=b.y-1&&a.right<=b.right+1&&a.bottom<=b.bottom+1;
  const name=e=>e.getAttribute('aria-label')||e.innerText?.trim().slice(0,56)||e.className||e.tagName;
  let controls=[],issues=[],rows=[];
  const buttons=[...root.querySelectorAll('button, [role="radio"], .mobile-check, .md-radio-row, .md-switch-row, .checkbox-row, summary, select, input:not([type="checkbox"]):not([type="radio"])')].filter(visible);
  for(const b of buttons){
    const r=b.getBoundingClientRect(), c=getComputedStyle(b);if(!isFull(r))continue;
    if(b.classList.contains('mobile-menu-backdrop'))continue;
    controls.push({name:name(b),rect:dim(b),font:c.fontSize,line:c.lineHeight});
    if(r.height<47.5||r.width<47.5)issues.push({type:'touch-target',name:name(b),rect:dim(b)});
    const icons=[...b.querySelectorAll('svg')].filter(visible).map(x=>x.getBoundingClientRect());
    let walkers=document.createTreeWalker(b,NodeFilter.SHOW_TEXT), node;
    while(node=walkers.nextNode()){
      if(!node.textContent.trim()||!visible(node.parentElement)||node.parentElement.closest('svg'))continue;
      if(node.parentElement.closest('.mobile-file-name,.mobile-file-meta,.md-list-copy'))continue; // filenames measured separately; ellipsis is allowed
      const range=document.createRange();range.selectNodeContents(node);
      for(const t of range.getClientRects()){
        if(t.width<.5||t.height<.5)continue;
        if(!within(t,r))issues.push({type:'text-outside-control',name:name(b),text:node.textContent.trim(),textRect:bounds(t),control:dim(b)});
        if(icons.some(icon=>intersect(icon,t)))issues.push({type:'icon-text-overlap',name:name(b),text:node.textContent.trim()});
      }
    }
  }
  const fileRows=[...root.querySelectorAll('.mobile-file-row')].filter(visible);
  for(const row of fileRows){
    const r=row.getBoundingClientRect();if(!isFull(r))continue;
    const entry=row.querySelector('.mobile-file-entry'), icon=row.querySelector('.mobile-file-icon'), copy=row.querySelector('.mobile-file-text'), label=row.querySelector('.mobile-file-name'), meta=row.querySelector('.mobile-file-meta'), more=row.querySelector('.mobile-row-more,.mobile-check'), textStyle=getComputedStyle(label), metaStyle=getComputedStyle(meta);
    const rr={name:label.textContent,grid:!!row.closest('.mobile-file-grid'),row:dim(row),entry:dim(entry),icon:dim(icon),label:dim(label),support:dim(meta),action:more?dim(more):null,iconGap:Math.round((copy.getBoundingClientRect().x-icon.getBoundingClientRect().right)*10)/10,glyph:dim(icon.querySelector("svg")),labelSize:textStyle.fontSize,line:textStyle.lineHeight,supportSize:metaStyle.fontSize,supportLine:metaStyle.lineHeight};rows.push(rr);
    for(const element of [entry,icon,copy,label,meta,more].filter(Boolean))if(!within(element.getBoundingClientRect(),r))issues.push({type:'file-row-overflow',name:label.textContent,element:element.className,row:dim(row),elementRect:dim(element)});
    if(intersect(icon.getBoundingClientRect(),label.getBoundingClientRect())||intersect(icon.getBoundingClientRect(),meta.getBoundingClientRect()))issues.push({type:'file-label-icon-overlap',name:label.textContent});
    if(more&&(intersect(label.getBoundingClientRect(),more.getBoundingClientRect())||intersect(meta.getBoundingClientRect(),more.getBoundingClientRect())))issues.push({type:'file-action-text-overlap',name:label.textContent});
    if(label.getBoundingClientRect().height<parseFloat(textStyle.lineHeight)-1||meta.getBoundingClientRect().height<parseFloat(metaStyle.lineHeight)-1)issues.push({type:'file-text-clipped',name:label.textContent,label:dim(label),meta:dim(meta)});
  }
  const toolbars=[...root.querySelectorAll('.app-header,.md-screen-bar,.mobile-file-toolbar,.mobile-file-crumb,.wizard-footer,.md-bottom-actions,.mobile-file-footer,.md-dialog .op-actions,.md-format-row,.md-home-row')].filter(visible).map(e=>({class:e.className,rect:dim(e),direct:[...e.children].filter(visible).map(x=>({name:name(x),rect:dim(x)}))}));
  for(const g of root.querySelectorAll('.app-header,.md-screen-bar,.mobile-file-toolbar,.mobile-file-crumb,.wizard-footer,.md-bottom-actions,.mobile-file-footer,.md-dialog .op-actions,.md-format-row,.md-home-row')){
    const children=[...g.children].filter(visible), r=g.getBoundingClientRect();if(!isFull(r))continue;
    for(let i=0;i<children.length;i++){const a=children[i].getBoundingClientRect();if(!within(a,r))issues.push({type:'toolbar-overflow',name:g.className,child:name(children[i])});for(let j=i+1;j<children.length;j++){let b=children[j].getBoundingClientRect();if(intersect(a,b))issues.push({type:'toolbar-overlap',name:g.className,first:name(children[i]),second:name(children[j])});}}
  }
  const fab=root.querySelector(".mobile-fab"), list=root.querySelector(".mobile-files");if(fab&&list&&intersect(fab.getBoundingClientRect(),list.getBoundingClientRect()))issues.push({type:"fab-obscures-content"});
  return JSON.stringify({viewport:[innerWidth,innerHeight],controls,issues,rows,toolbars});
})()
