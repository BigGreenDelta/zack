const all=(what,root=document)=>[...root.querySelectorAll(what)],wait=ms=>new Promise(done=>setTimeout(done,ms));
const told=(b,done)=>{const say=b.textContent;b.textContent=done;setTimeout(()=>b.textContent=say,2e3)};
const copier=(near,text,say,done,look)=>{if(!navigator.clipboard)return;const b=document.createElement("button");b.type="button";b.className=look||"";b.textContent=say;b.onclick=()=>navigator.clipboard.writeText(text()).then(()=>told(b,done),()=>getSelection().selectAllChildren(near));near.after(b)};
const dress=root=>{for(const t of all("time",root))t.textContent=new Date(t.dateTime).toLocaleString(document.documentElement.lang||undefined,{dateStyle:"medium",timeStyle:"short"});for(const l of all("[data-copy]",root))copier(l,()=>l.textContent,l.dataset.copy,l.dataset.done,l.dataset.look)};
// The whole text comes only when somebody wants it. Where that fails, the next press opens it.
const take=a=>{a.onclick=e=>{e.preventDefault();const text=fetch(a.href).then(r=>r.ok?r.text():Promise.reject()).then(t=>new Blob([t],{type:"text/plain"}));navigator.clipboard.write([new ClipboardItem({"text/plain":text})]).then(()=>told(a,a.dataset.take),()=>{a.onclick=null})}};
const seen=()=>document.hidden?new Promise(done=>document.addEventListener("visibilitychange",done,{once:true})):0;
const fresh=async()=>new DOMParser().parseFromString(await(await fetch(location.pathname,{headers:{accept:"text/html"}})).text(),"text/html");
// The link has ended: only what somebody typed stays, to be copied.
const ended=async()=>{const text=all("textarea").find(t=>t.value.trim());if(!text)return location.reload();const over=await fresh(),note=document.createElement("p"),words=all("[data-copy]")[0]?.dataset;note.textContent=text.dataset.unsent||"";text.readOnly=true;document.querySelector("main").replaceChildren(...over.querySelector("main").childNodes,note,text);if(words)copier(text,()=>text.value,words.copy,words.done)};
// What somebody changes right now stays as it is.
const renew=async()=>{const next=await fresh(),now=next.querySelector("[data-last]");if(!now)return;for(const l of all("[data-live]")){const to=next.querySelector(`[data-live="${l.dataset.live}"]`);if(!to||all("textarea",l).some(t=>t.value!=t.defaultValue))continue;l.replaceChildren(...to.childNodes);dress(l)}box.dataset.last=now.dataset.last};
const box=document.querySelector("[data-last]");
dress(document);
if(navigator.clipboard&&window.ClipboardItem)all("[data-take]").forEach(take);
if(box)(async()=>{let rest=0;for(;;){await seen();const began=Date.now();try{const r=await fetch(location.pathname+"?news="+box.dataset.last,{headers:{accept:"text/plain"}});if(r.status==404)return await ended();const n=await r.text(),last=+box.dataset.last;if(!r.ok||!/^\d+$/.test(n))rest=6e4;else{if(+n>last)await renew();rest=+box.dataset.last>last||Date.now()-began>1e4?0:Math.min(6e4,Math.max(5e3,2*rest))}}catch{rest=Math.min(6e4,Math.max(1e4,2*rest))}await wait(500+rest)}})();
