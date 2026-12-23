"use strict"
const lab=createLab(snapshot)
const el=id=>document.getElementById(id)
const tabs=['Assignments','Project memory','Directory','Models','Scale test','Findings']
let intent='code',level='medium',scope='Both'
let tab=0,lead='neon',scenario='project',tick=1,selected='02',share=true,overrides={},size=1000,department='All',page=0,fault='throttled',family='All',filter='All'
const cap=s=>s==='xhigh'?'XHigh':s[0].toUpperCase()+s.slice(1)
const state=s=>`<span class="status ${s}">${s}</span>`
const pill=s=>`<span class="pill">${s}</span>`
const select=(id,title,dict,value)=>`<label>${title}<select id="${id}" aria-label="${title}">${Object.entries(dict).map(([v,label])=>`<option value="${v}" ${String(value)===v?'selected':''}>${label}</option>`).join('')}</select></label>`
const options=arr=>Object.fromEntries(arr.map(t=>[t,t]))
const hero=(tag,title,text,actions='')=>`<div class="hero row"><div><div class="eyebrow">${tag}</div><h1>${title}</h1><p>${text}</p></div><div class="actions">${actions}</div></div>`
const metrics=values=>`<div class="meters">${values.map(([n,label])=>`<div class="meter"><strong class="tabular">${n}</strong><p>${label}</p></div>`).join('')}</div>`
const card=(title,text)=>`<div class="box pad"><h2>${title}</h2><p>${text}</p></div>`
const line=(name,value)=>`<div class="line"><span>${name}</span><strong>${value}</strong></div>`
const table=(head,rows)=>`<div class="table"><table><thead><tr>${head.map(h=>`<th>${h}</th>`).join('')}</tr></thead><tbody>${rows.map(row=>`<tr>${row.map(c=>`<td>${c}</td>`).join('')}</tr>`).join('')}</tbody></table></div>`
const go=(n,text)=>`<button class="link" data-tab="${n}">${text} →</button>`
const sizeOptions=()=>select('size','Logical roles',{100:'100 roles',1000:'1,000 roles'},size)
function diagram(){
 const graph=lab.plan(lead,scenario,overrides),jobs=lab.evaluate(graph,tick,share)
 const picked=jobs.find(j=>j.id===selected)||jobs[0]
 const current=jobs.filter(j=>j.state==='Running')
 const blocked=jobs.filter(j=>j.state==='Blocked')
 const done=jobs.filter(j=>j.state==='Done')
 const simple=scenario==='simple'
 const end=tick===graph.waves.length
 const steps=graph.waves.map((w,i)=>`<button class="${i===tick?'current':i<tick?'past':''}" data-step="${i}" ${blocked.length&&i>1?'disabled':''}><span><b>0${i+1}</b>${w}</span></button>`).join('')
 const note=blocked.length?'Source excerpts withheld. The audit and test need evidence. Independent work can finish. Dependent tasks stay blocked.':end?(simple?'Lookup complete. No team or workspace was started.':'Simulation complete. Both reviews reached the lead. No real files changed.'):graph.notes[tick]
 const nextDisabled=end||blocked.length&&tick>=2
 const counts=['All','Running','Queued','Done','Blocked']
 const visible=jobs.filter(j=>filter==='All'||j.state===filter).sort((a,b)=>Number(b.state==='Running')-Number(a.state==='Running'))
 const tasks=visible.map(j=>`<button class="job" data-job="${j.id}" aria-pressed="${picked.id===j.id}"><span class="num">${j.id}</span><span><strong>${j.title}</strong><small>${j.kind} · ${graph.waves[j.wave]}</small></span><span class="who">${j.name} · ${cap(j.effort)}<small>${j.provider}</small></span>${state(j.state)}</button>`).join('')
 const levels=lab.routes.filter(r=>r.base===picked.base).map(r=>r.effort).filter(e=>!(picked.kind==='Specialist' && picked.base===(lead==='neon'?'gemini-4-neon':'gpt-6.3-astra') && e==='xhigh'))
 const effort=['Lead','Workspace'].includes(picked.kind)?cap(picked.effort):select('effort','Simulated effort',Object.fromEntries(levels.map(e=>[e,cap(e)])),picked.effort)
 const follow=jobs.filter(j=>j.deps.includes(picked.id))
 const related=list=>list.map(j=>`<button class="link" data-job="${j.id}">${j.id} · ${j.title} ↗</button>`).join('')||'<small>None</small>'
 const inspector=`<aside id="inspector" tabindex="-1"><button class="link back" id="back">↑ Back to assignments</button><div class="box pad detail">
 <div class="row"><span class="tag">Task ${picked.id} / ${picked.kind}</span>${state(picked.state)}</div>
 <h2>${picked.title}</h2><p>${picked.reason||picked.why}</p>
 <hr>${line('Owner',picked.name)}${line('Connection',picked.provider)}
 <div class="line">${typeof effort==='string' && effort.startsWith('<label>')?`<div class="actions">${effort}</div><small>${picked.effort===picked.defaultEffort?'Suggested':'Manual override'}</small>`:`<span>Effort</span><strong>${effort}</strong>`}</div>
 <div class="callout"><div class="eyebrow">Proposed request</div><code>${picked.routeId+(picked.family==='GPT'?' · '+picked.effort:'')}</code><p>${picked.kind==='Workspace'?'Workspace access under existing approvals':'Supplied text only'} · No model called</p></div>
 <div class="callout"><div class="eyebrow">Expected handoff</div><h3>${picked.artifact}</h3></div>
 <hr><h3>Depends on</h3>${related(jobs.filter(x=>picked.deps.includes(x.id)))}<h3>Passes work to</h3>${related(follow)}
 </div>${!simple?`<div class="box pad"><label class="check"><input id="share" type="checkbox" ${share?'checked':''}> Allow approved source excerpts</label><p>Change this setting to replay the example with a different sharing policy.</p>${go(1,'Inspect project memory')}</div>`:''}</aside>`
 return hero('Workflow simulation',simple?'Look up one decision':'Recover missing report evidence',simple?'Use the shortest path for one approved fact.':'Follow a report from the initial brief to the final review.',select('scenario','Example',{project:'Multi-step fix',simple:'Simple lookup'},scenario)+(simple?'':select('lead','Orchestrator',{neon:'Neon XHigh',astra:'Astra 6.3 XHigh'},lead)))+
 `<section class="box wave"><div class="tracks">${steps}</div><div class="row"><p aria-live="polite">${note}</p><div class="actions"><button data-step="0">Reset</button>${blocked.length&&tick>=2?`<button class="primary" data-tab="1">See blockers →</button>`:`<button class="primary" id="next" data-step="${tick+1}" ${nextDisabled?'disabled':''}>${end?'Complete':tick===graph.waves.length-1?'Finish':'Next step →'}</button>`}</div></div></section>
 <div class="grid"><div class="box"><div class="head row"><div><h2>Assignments</h2><p>${current.length} running · ${jobs.length-current.length-done.length-blocked.length} queued · ${done.length} done${blocked.length?' · '+blocked.length+' blocked':''}</p></div><div class="actions">${select('filter','Show tasks',options(counts),filter)}</div></div>${tasks||'<div class="listitem">No matching tasks at this step.</div>'}</div>${inspector}</div>`
}
function knowledge(){
 const items=[
 ['Project decision','Use one approved writer for the workspace.','Current · approved for both accounts','Done'],
 ['Relevant source excerpt','The sample report is clipped before review.',share?'Current · shared with assigned specialists':'Withheld by the project setting',share?'Done':'Blocked'],
 ['Derived test brief','The test proposal depends on the source excerpt.',share?'All sources permitted':'Inherits the source restriction',share?'Done':'Blocked'],
 ['Earlier implementation','The file changed after verification.','Stale · recheck before reuse','Blocked'],
 ['Private notebook','Private notes and unrelated projects remain isolated.','Outside provider scope','Blocked']]
 return hero('Sharing policy · Example','One project, two accounts','Every task receives only the approved facts it needs.',`<label class="check"><input type="checkbox" id="share" ${share?'checked':''}> Allow approved source excerpts</label>`)+
 `<div class="grid"><section class="box"><div class="head"><h2>Proposed evidence</h2><p>Illustrative records only. Private notes are never loaded.</p></div>`+
 items.map(([name,body,info,s])=>`<div class="listitem"><div class="row"><h3>${name}</h3><span class="status ${s}">${s==='Done'?'Eligible':'Withheld'}</span></div><p>${body}</p><small>${info}</small></div>`).join('')+
 `</section><div><div class="box pad"><div class="eyebrow">Replay the fix</div><h2>${share?'Both accounts can help':'Evidence required'}</h2><p>${share?'The audit specialist can trace the code and Sonnet can prepare a test. Both receive only the approved material.':'The dependent review is blocked. A model cannot authorize its own access. The approved decision stays available.'}</p><button class="primary" id="replay">Show affected tasks →</button></div>
 <div class="box pad"><h2>${snapshot.memory.checksPassed} policy checks passed</h2><p>Offline tests cover changed sources, other projects, expired grants, conflicts and deleted records. Production storage and secret detection remain untested.</p><details><summary>See the checks</summary><ol>${snapshot.memory.passed.map(t=>`<li>${t}</li>`).join('')}</ol></details></div></div></div>`
}
function roster(){
 const all=lab.directory(size),rows=all.filter(r=>department==='All'||department===r.team)
 const chart=`<section class="box pad org" aria-label="Organization chart">
 <div class="row"><div><h2>Reporting structure</h2><p>Filter the directory by selecting a department below.</p></div><span class="tag">0 active calls · simulation</span></div>
 <div class="owner">You <small>Objectives, access and budget</small></div>
 <div class="stem"></div>
 <button class="chief" data-dept="All" aria-pressed="${department==='All'}">${lead==='neon'?'Neon XHigh':'Astra 6.3 XHigh'}<small>Orchestrator · All departments</small></button>
 <div class="stem"></div>
 <div class="branches">${lab.teams.map((name,i)=>`<button data-dept="${name}" aria-pressed="${department===name}"><small>${String(i+1).padStart(2,'0')}</small><strong>${name}</strong><span>${size/10} roles</span></button>`).join('')}</div></section>`
 return hero('Organization design' ,'Role directory','Ten departments. Each role defines a job that can be staffed when needed.',sizeOptions()+select('department','Department',options(['All',...lab.teams]),department))+chart+
 `<div class="box"><div class="head row"><div><h2>${rows.length.toLocaleString('en')} role templates</h2><p>These roles are available for planning. Browsing them starts zero workers.</p></div>${go(4,'Inspect the queue tests')}</div>`+
 table(['Role','Department','Responsibility'],rows.slice(page*10,page*10+10).map(r=>[`<code>${r.id}</code> <b>${r.title}</b>`,r.team,r.duty]))+
 `<div class="head row"><small>Page ${page+1} of ${rows.length/10}</small><div class="actions"><button id="prevPage" ${page?'':'disabled'}>Previous</button><button id="nextPage" ${page+1<rows.length/10?'':'disabled'}>Next</button></div></div></div>`
}
function models(){
 const groups=new Map()
 const suggestions=lab.recommend(intent,level,scope==='Both'?['ChatGPT','Antigravity']:[scope],['gemini-4-neon'])
 const suggestion=suggestions[0]
 const router=`<div class="box pad"><div class="row"><h2>Try a specialist assignment</h2><span class="tag">Neon reserved as lead</span></div><p>Explore a starting rule for each task. These choices reflect hypotheses to test. No quality scores are assumed.</p>
 <div class="actions controls">${select('intent','Task',{index:'Index evidence',code:'Propose a patch',audit:'Trace a defect',design:'Design the flow',verify:'Review a change'},intent)}${select('level','Requested effort',{low:'Low',medium:'Medium',high:'High',xhigh:'XHigh',max:'Max',ultra:'Ultra',persistent:'Persistent'},level)}${select('scope','Eligible account',{Both:'Both accounts',ChatGPT:'ChatGPT only',Antigravity:'Antigravity only'},scope)}</div>
 <div class="callout" aria-live="polite">${suggestion?`<h3>${suggestion.name} · ${cap(level)} · ${suggestion.provider}</h3><code>${suggestion.id}${suggestion.family==='GPT'?' · '+level:''}</code><p>${suggestions.length>1?'Other candidates in this rule include '+suggestions.slice(1).map(s=>s.name).join(' and ')+'.':'Only one match in this rule.'}</p>`:'<h3>Blocked · No matching candidate in this rule</h3><p>Change the request or review other catalog entries. The effort and account have been preserved.</p>'}</div></div>`
 
 for(const r of lab.routes.filter(r=>family==='All'||r.family===family)){
  if(!groups.has(r.base))groups.set(r.base,{...r,levels:[]})
  groups.get(r.base).levels.push(r.effort)
 }
 const order=['low','medium','high','xhigh','max','ultra','persistent']
 return hero('Catalog snapshot · 23 Dec 2026','Available model settings','15 model names across three families. Each setting is a candidate for testing.',select('family','Model family',options(['All','GPT','Gemini','Claude']),family))+
 metrics([[53,'GPT settings'],[15,'Direct Gemini variants'],[6,'Claude variants'],[2,'Separate Google presets']])+router+
 `<div class="box"><div class="head"><h2>Model and effort combinations</h2><p>Choose an assignment to try supported efforts. Extra GPT levels require separate evaluation before automatic use.</p></div>`+
 table(['Model','Connection','Advertised effort'],[...groups.values()].map(r=>[`<b>${r.name}</b><br><code>${r.base}</code>`,r.provider,order.filter(e=>r.levels.includes(e)).map(e=>pill(cap(e))).join('')]))+
 `<div class="listitem"><p>GPT uses a separate effort field. Antigravity uses exact variant IDs. Its two native Orchestrator presets are excluded from the 74 direct choices. No hosted quality ranking or remaining capacity is implied.</p></div></div>`
}
function scale(){
 const result=snapshot.stress.results.find(r=>r.size===size && r.scenario===fault)
 const range=k=>{const [min,max]=result.ranges[k];return min===max?min:min+'–'+max}
 return hero('Scheduler simulation','What happens at scale?', 'Replay the measured ranges from 64 seeds per setting. Each group has ten dependent stages.',select('size','Stages',{100:'100 stages',1000:'1,000 stages'},size)+select('fault','Conditions',{normal:'Normal',throttled:'Rate limits',dependencyFailure:'Helper fails',cancel:'Early stop'},fault))+
 metrics([[range('done'),'Stages finished'],[range('advisorStarts'),'Advisor starts'],[range('retries'),'Retries included'],[range('writes'),'Workspace stages']])+
 `<div class="grid half"><div class="box pad"><h2>Peak concurrency</h2><p>One advisory pool with a separate workspace lane.</p><hr>`+
 Object.entries({advisors:'All advisors',chatgpt:'ChatGPT',antigravity:'Antigravity',writer:'Workspace writer'}).map(([k,title])=>`<div class="line"><span>${title}</span><strong>${result.peaks[k]} of ${snapshot.stress.limits[k]}</strong></div>`).join('')+
 `<hr><p>Provider ceilings are test assumptions. These runs measure scheduling behavior with artificial time and simulated failures.</p></div><div class="box pad"><h2>Recovery and handoffs</h2><hr>`+
 Object.entries({resumes:'Resumed after peer help',failed:'Failed',blocked:'Blocked by a dependency',cancelled:'Cancelled',lateIgnored:'Late results ignored'}).map(([k,title])=>line(title,range(k))).join('')+
 `<hr><p>${({normal:'No retries. Each workspace change happens once.',throttled:'A provider cooldown delays its queued jobs. Transient faults clear by the third attempt.',dependencyFailure:'One helper exhausts its attempts. Its dependent write is withheld. Unrelated groups finish.',cancel:'Stop prevents all new starts and retries. Results already in flight are ignored.'})[fault]}</p></div></div>`
}
function findings(){
 const r=snapshot.sample.find(row=>row.phase==='complete')
 return hero('Local evidence · ExUI 0.3.1','How much work was delegated?', '15 completed Astra-led team turns across two chats on 22 Dec 2026. Six stopped turns are excluded.')+
 metrics([[r.one+' / '+r.turns,'Had one specialist'],[r.files,'Explicit files shared'],[r.clipped+' / '+r.assignments,'Reports cut short'],[r.userVotes,'User ratings']])+
 `<div class="grid half"><div class="box"><div class="head"><h2>Specialists per completed turn</h2><p>The ceiling was six in every case.</p></div>`+
 table(['Specialists','Turns'],['one','two','three','four','five','six'].map((k,i)=>[i+1,r[k]]))+
 `<div class="listitem"><p>${r.gemini} Gemini, ${r.claude} Claude and ${r.gpt} GPT assignments. All used automatic selection. No solo-turn denominator or verified quality score is available.</p></div></div>
 <div>${card('What happened under Neon','On the current request, four specialists replied. Astra had no source evidence for its audit. The reviewer reported incomplete inputs. This separate case is outside the historical sample.')}${card('Reproduced on a matching build','In a disposable copy with simulated providers, a blocked audit counted as done. The last marker in a long report was missing for Opus, the workspace and Neon. All three saw it in the short control.')}${card('What to change first','Supply the approved evidence before assignments, require a usable result, keep full artifacts available and let a second model review what changed.')}</div></div>`
}
function render(focus=''){
 el('tabs').innerHTML=tabs.map((t,i)=>`<button data-tab="${i}" aria-current="${tab===i}">${t}</button>`).join('')
 el('screen').innerHTML=[diagram,knowledge,roster,models,scale,findings][tab]()
 if(focus) document.querySelector(focus)?.focus({preventScroll:true})
}
function advance(step){
 tick=step
 filter='All'
 const jobs=lab.evaluate(lab.plan(lead,scenario,overrides),tick,share)
 selected=(jobs.find(j=>j.state==='Running')||jobs.find(j=>j.state==='Blocked')||jobs.at(-1)).id
}
document.addEventListener('click',e=>{
 const b=e.target.closest('button')
 if(!b||b.disabled)return
 const d=b.dataset
 if(d.tab!=null){tab=Number(d.tab);render('nav [aria-current=true]');window.scrollTo(0,0);return}
 if(b.id==='back'){document.querySelector('.job')?.focus();window.scrollTo(0,0);return}
 if(d.dept){department=d.dept;page=0;render('[data-dept="'+department+'"]');document.querySelector('.org + .box').scrollIntoView({block:'nearest'});return}
 if(d.job){selected=d.job;filter='All';render('[data-job="'+selected+'"]');if(matchMedia('(max-width: 790px)').matches){el('inspector').focus();el('inspector').scrollIntoView({block:'start'})}return}
 if(d.step!=null){advance(Number(d.step));render(b.id==='next'?'#next':'.current');return}
 if(b.id==='replay'){scenario='project';overrides={};tab=0;advance(1);selected='02';render();window.scrollTo(0,0);return}
 if(b.id==='prevPage'||b.id==='nextPage'){page+=b.id==='prevPage'?-1:1;render('#'+b.id)}
})
document.addEventListener('change',e=>{
 const {id,value,checked}=e.target
 switch(id){
 case 'scenario':scenario=value;overrides={};advance(scenario==='simple'?0:1);break
 case 'lead':lead=value;overrides={};advance(1);break
 case 'effort':overrides[selected]=value;break
 case 'share':share=checked;advance(scenario==='simple'?0:1);if(!share&&scenario==='project')selected='02';break
 case 'filter':{filter=value; const match=lab.evaluate(lab.plan(lead,scenario,overrides),tick,share).find(j=>j.state===value);if(match)selected=match.id;break}
 case 'family':family=value;break
 case 'intent':intent=value;break
 case 'level':level=value;break
 case 'scope':scope=value;break
 case 'size':size=Number(value);page=0;break
 case 'department':department=value;page=0;break
 case 'fault':fault=value;break
 default:return
 }
 render('#'+id)
})
render()
