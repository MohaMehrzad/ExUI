// Run with Node 24. No network, providers or project access.
const assert = require('node:assert/strict')
const {readFileSync} = require('node:fs')
const {join} = require('node:path')
const read = name => readFileSync(join(__dirname,name),'utf8')
const data = JSON.parse(read('snapshot.js').replace(/^const snapshot = /,''))
const lab=require('./lab.js')(data)
assert.deepEqual(data.gpt,JSON.parse(read('evidence/gpt.json')))
assert.deepEqual(data.agy,read('evidence/accounts.tsv').trim().split('\n').map(l=>l.split('\t')[0]))
for(const [key,name] of Object.entries({sample:'evidence/sample',stress:'stress',memory:'memory-results'})){
  assert.deepEqual(data[key],JSON.parse(read(name+'.json')))
}
assert.equal(lab.routes.length,74)
const accounts=['ChatGPT','Antigravity']
const roles=['index','code','audit','design','verify']
for(const r of lab.routes){
  assert.equal(lab.resolve(r.base,r.effort),r)
  assert.ok(roles.some(task=>lab.recommend(task,r.effort,[r.provider]).includes(r)))
  assert.ok(r.family==='GPT'?data.gpt[r.id].includes(r.effort):data.agy.includes(r.id)&&r.id.endsWith('-'+r.effort))
}
assert.equal(new Set(lab.routes.map(r=>r.base+'/'+r.effort)).size,74)
assert.ok(!lab.routes.some(r=>r.id.includes('orchestrator')))
assert.throws(()=>lab.resolve('claude-sonnet-5-5','xhigh'),/Unsupported/)
assert.throws(()=>lab.resolve('gpt-missing','medium'),/Unsupported/)
assert.deepEqual(lab.recommend('audit','persistent',['Antigravity']),[])
assert.deepEqual(lab.recommend('verify','high',[]),[])
assert.deepEqual(lab.recommend('index','medium',accounts,[],[]),[])
assert.equal(lab.recommend('verify','high',accounts,['claude-opus-5-5'])[0].family,'GPT')
assert.throws(()=>lab.plan('neon','project',{'01':'medium'}),/Fixed/)
assert.throws(()=>lab.plan('neon','project',{'03':'xhigh'}),/Unsupported/)
for(const lead of ['astra','neon']){
  assert.equal(lab.plan(lead,'simple').jobs.length,1)
  const graph=lab.plan(lead)
  assert.equal(graph.jobs.length,12)
  assert.equal(new Set(graph.jobs.map(j=>j.id)).size,12)
  assert.equal(graph.jobs[0].name,lead==='neon'?'Neon':'Astra 6.3')
  for(const j of graph.jobs) assert.equal(j.routeId,lab.resolve(j.base,j.effort).id)
  for(let i=0;i<=graph.waves.length;i++){
    const tasks=lab.evaluate(graph,i)
    const active=tasks.filter(t=>t.state==='Running')
    for(const job of active) assert.ok(job.deps.every(d=>tasks.find(t=>t.id===d).state==='Done'))
    for(const provider of accounts) assert.ok(active.filter(t=>t.provider===provider).length<=3)
    assert.ok(active.length<=6)
    if(i===1) assert.equal(new Set(active.map(t=>t.family)).size,3)
    if(i===5) assert.deepEqual(active.map(t=>t.id),['10','11'])
  }
  assert.ok(lab.evaluate(graph,7).every(t=>t.state==='Done'))
  for(const t of lab.evaluate(graph,7,false)){
    if(!['01','04','05','06'].includes(t.id))assert.equal(t.state,'Blocked')
  }
}
for(const n of [100,1000]){
  const roster=lab.directory(n)
  assert.equal(new Set(roster.map(r=>r.team+'/'+r.title+'/'+r.scope)).size,n)
  assert.equal(new Set(roster.map(r=>r.id)).size,n)
}
console.log('PASS · 74 catalog choices, task routing, exact effort, both leads, handoffs, blocked dependencies and 100 / 1,000 role uniqueness')
