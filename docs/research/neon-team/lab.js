"use strict"
// Offline workflow model. The catalog is a local snapshot. No provider calls.
function createLab(data) {
  const labels = {
    'gemini-4-neon':'Neon', 'gemini-4-hydrogen':'Hydrogen', 'gemini-4-carbon':'Carbon',
    'gemini-helium':'Helium', 'claude-opus-5-5':'Opus 5.5', 'claude-sonnet-5-5':'Sonnet 5.5'
  }
  const routes = []
  for(const [id, efforts] of Object.entries(data.gpt)) {
    const [prefix,version,name] = id.split('-')
    for(const effort of efforts) routes.push({id,base:id,effort,name:name[0].toUpperCase()+name.slice(1)+' '+version,provider:'ChatGPT',family:'GPT'})
  }
  for(const id of data.agy) {
    const split = id.lastIndexOf('-'), base = id.slice(0,split)
    if(!Object.hasOwn(labels,base)) continue
    routes.push({id,base,name:labels[base],effort:id.slice(split+1),provider:'Antigravity',family:id.startsWith('claude')?'Claude':'Gemini'})
  }
  function resolve(base, effort) {
    const hit = routes.find(r=>r.base===base && r.effort===effort)
    if(!hit) throw new Error('Unsupported model or effort')
    return hit
  }
  const gpt='gpt-6.3-astra', neon='gemini-4-neon', sonnet='claude-sonnet-5-5'
  const waves = ['Plan','Divide','Consult','Refine','Workspace','Verify','Deliver']
  const notes = [
    'Check the project and sharing policy. Assign each outcome to an owner.',
    'Five specialists work from the same approved evidence. Only the workspace can change files.',
    'Sonnet hands its open question to Sol. The waiting task releases its slot.',
    'Sonnet resumes with the boundary case. Completed tasks stay closed.',
    'One workspace executor applies the proposal under the original permissions and records the checks.',
    'Opus reviews the actual change. A separate GPT compares test output against the acceptance criteria.',
    'The lead reconciles the evidence and discloses remaining limits. Only supported claims are included.'
  ]
  function plan(lead='neon',scenario='project',overrides={}) {
    if(!['astra','neon'].includes(lead) || !['project','simple'].includes(scenario)) throw new Error('Unknown workflow')
    const chief = lead==='neon'?neon:gpt
    const jobs = []
    function add(id,wave,title,base,effort,deps,artifact,why,kind='Specialist',requiresSource=false) {
      if(jobs.some(x=>x.id===id)||deps.some(d=>!jobs.some(x=>x.id===d && x.wave<wave))) throw new Error('Invalid handoff')
      if((kind==='Lead'||kind==='Workspace') && overrides[id]!==undefined) throw new Error('Fixed route')
      const chosen=resolve(base,overrides[id]??effort)
      if(kind==='Specialist' && chosen.base===chief && chosen.effort==='xhigh') throw new Error('Lead cannot review its own work')
      jobs.push({...chosen,id,wave,title,routeId:chosen.id,defaultEffort:effort,deps,artifact,why,kind,requiresSource})
    }
    if(scenario==='simple'){
      add('01',0,'Summarize an approved decision','gpt-6-luna','low',[],'A one-line answer with its source','Single lookup. Use the approved decision only. Skip planning, review and workspace actions.','Direct')
      return {jobs,waves:['Answer'],notes:['One lookup needs one model. The orchestrator stays idle.']}
    }
    add('01',0,'Set acceptance criteria',chief,'xhigh',[],'A task graph with named owners','Preserve the end of a long report in every downstream view. Retain the original file permissions.','Lead')
    add('02',1,'Trace the lost evidence',chief===neon?gpt:"gpt-6.1-terra",'high',['01'],'Source map · clipping before review','Trace the report from the producer through storage and review using approved code excerpts. Cite each transition.','Specialist',true)
    add('03',1,'Design the regression test',sonnet,'medium',['01'],'Test outline · question for Sol','Compare short and long reports and ask which byte boundary breaks a multi-byte character.','Specialist',true)
    add('04',1,'Map the review experience','gemini-4-carbon','high',['01'],'Report preview and recovery flow','Design a visible warning, a reference to the full report and a clear state when access is denied.')
    add('05',1,'Index the sample reports','gemini-helium','low',['01'],'Three fixture summaries','Tag the blocked, short and long examples by outcome. This task only needs the sanitized test summary.')
    add('06',1,'Check failure handling','gpt-6.2-sol','medium',['01'],'Failure matrix · unavailable artifacts','Separate denied, expired and missing evidence. Define what should block a review.')
    add('07',2,'Answer Sonnet’s question','gpt-6.2-sol','high',['03'],'Boundary case · split a UTF-8 character','Examine a report whose last character crosses byte 12,288. Return the smallest failing example to Sonnet.','Specialist',true)
    add('08',3,'Finish the test proposal',sonnet,'high',['02','03','07'],'Test cases with end markers','Use the source map and Sol’s boundary example. Require an intact artifact or an explicit blocked result.','Specialist',true)
    add('09',4,'Apply and test in one workspace',gpt,'xhigh',['02','04','05','06','08'],'Proposed diff, checks and artifact references','A single executor handles approved changes, including the review handoff. This demonstration never writes to your project.','Workspace',true)
    add('10',5,'Review the change independently','claude-opus-5-5','high',['09'],'Review verdict with evidence IDs','Check the resulting diff against the original acceptance criteria and reject missing proof.','Specialist',true)
    add('11',5,'Reconcile test evidence','gpt-6.1-terra','medium',['09'],'Control and regression comparison','Compare both end markers and verify the missing-evidence case blocks completion.')
    add('12',6,'Deliver the verified result',chief,'xhigh',['10','11'],'Answer linked to both reviews','Summarize contributions, failures and uncertainty. Do not invent test outcomes.','Lead')
    return {jobs,waves,notes}
  }
  function evaluate(graph,tick,share=true){
    if(!Number.isInteger(tick)||tick<0||tick>graph.waves.length) throw new Error('Invalid step')
    const tasks=[]
    for(const j of graph.jobs){
      const held=j.deps.some(d=>tasks.find(t=>t.id===d)?.state==='Blocked')
      const denied=j.requiresSource && !share
      let state='Queued'
      if(held||denied) state='Blocked'
      else if(j.wave<tick) state='Done'
      else if(j.wave===tick) state='Running'
      tasks.push({...j,state,reason:held?'A prerequisite has no usable result.':denied?'Source sharing is off. Request a permitted excerpt.':''})
    }
    return tasks
  }
  const teams=['Architecture','Engineering','Product design','Quality','Research','Operations','Documentation','Data','Privacy','Reliability']
  const scopes=['Provider routing','Project memory','Task queue','Approvals','Reporting','Team settings','Evidence access','Peer help','Session history','Cost controls']
  const skills=['Analyst','Planner','Designer','Implementer','Reviewer','Tester','Editor','Investigator','Coordinator','Verifier']
  const actions=['Trace inputs for','Define success criteria for','Sketch alternatives for','Propose changes for','Challenge assumptions about','Reproduce edge cases in','Explain decisions about','Investigate failures in','Resolve dependencies for','Independently check']
  function directory(count){
    if(![100,1000].includes(count)) throw new Error('Invalid roster')
    return Array.from({length:count},(_,i)=>{
      const dept=i%10,skill=Math.floor(i/10)%10,scope=(skill+Math.floor(i/100))%10
      return {id:'R'+String(i+1).padStart(4,'0'),team:teams[dept],title:skills[skill],scope:scopes[scope],duty:actions[skill]+' '+scopes[scope].toLowerCase()+' from the perspective of '+teams[dept].toLowerCase()+'.'}
    })
  }
  // Unmeasured priors only. Exclude any unavailable or unauthorized provider
  // before considering a model. Never silently change a requested effort.
  const preferences={
    index:['gpt-6-luna','gemini-helium','gemini-4-hydrogen','gpt-5.6-luna'],
    code:[sonnet,'gpt-6.2-sol','gemini-4-hydrogen','gpt-6-sol'],
    audit:[gpt,'gemini-4-carbon','claude-opus-5-5','gpt-6.2-astra'],
    design:['gemini-4-carbon','gpt-6.1-sol',sonnet],
    verify:['claude-opus-5-5','gpt-6.1-terra',neon,'gpt-6-astra']
  }
  function recommend(kind,effort,providers,excluded=[],permitted=routes){
    if(!Object.hasOwn(preferences,kind) || !Array.isArray(providers)) throw new Error('Invalid request')
    const viable=permitted.filter(r=>providers.includes(r.provider)&&r.effort===effort&&!excluded.includes(r.base))
    const priority=r=>preferences[kind].includes(r.base)?preferences[kind].indexOf(r.base):Infinity
    return viable.filter(r=>Number.isFinite(priority(r))).sort((a,b)=>priority(a)-priority(b))
  }
  return {routes,resolve,plan,evaluate,teams,directory,recommend}
}
if(typeof module!=='undefined') module.exports=createLab
