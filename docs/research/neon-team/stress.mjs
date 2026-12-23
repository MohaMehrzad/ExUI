// Run with Node 24 from this folder. No dependencies, account access or network.
// node stress.mjs > stress.json
// Each node is a stage, including peer help and resume. Times are artificial ticks.
import assert from 'node:assert/strict'

const limits = { advisors: 6, chatgpt: 3, antigravity: 3, writer: 1, attempts: 3 }
const seeds = 64
const scenarios = ['normal', 'throttled', 'dependencyFailure', 'cancel']
const lanes = ['chatgpt', 'antigravity', 'writer']
const stages = [
  ['research', []],
  ['ask', [0]],
  ['help', [1]],
  ['resume', [1, 2]],
  ['independent', []],
  ['proposal', [3, 4]],
  ['apply', [5]],
  ['testReview', [6]],
  ['diffReview', [6]],
  ['synthesis', [7, 8]]
]

function graph(size, seed) {
  assert.ok(size > 0 && size % stages.length === 0)
  return Array.from({ length: size }, (_, id) => {
    const base = id - id % stages.length
    const [stage, deps] = stages[id - base]
    // Ask and resume stay on the same provider. Help and the two reviews alternate.
    const lane = stage === 'apply' ? 'writer' : lanes[(id + base / stages.length + seed) % 2]
    return { id, stage, lane, deps: deps.map(d => base + d), state: 'queued', ready: 0, attempts: 0 }
  })
}

function validate(tasks) {
  const visiting = new Set()
  const seen = new Set()
  function visit(id) {
    if (seen.has(id)) return
    if (!tasks[id]) throw new Error('Unresolved prerequisite')
    if (visiting.has(id)) throw new Error('Dependency cycle')
    visiting.add(id)
    for (const dep of tasks[id].deps) visit(dep)
    visiting.delete(id)
    seen.add(id)
  }
  for (const task of tasks) visit(task.id)
}

function simulate(size, seed, scenario) {
  const tasks = graph(size, seed)
  validate(tasks)
  let state = seed
  const random = n => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0
    return Math.floor((state / 2 ** 32) * n)
  }
  const cooldown = { chatgpt: 0, antigravity: 0, writer: 0 }
  const peak = { advisors: 0, chatgpt: 0, antigravity: 0, writer: 0 }
  const stats = {
    advisorStarts: 0, writes: 0, retries: 0, rateLimits: 0, resumes: 0,
    lateIgnored: 0, retriesCancelled: 0, ticks: 0
  }
  let running = []
  let stopped = false
  let startsAtStop = 0
  let remaining = size
  const deadline = size * 40
  for (let tick = 0; tick < deadline && (remaining || running.length); tick++) {
    stats.ticks = tick
    if (scenario === 'cancel' && !stopped && running.length &&
        tasks.some(t => t.state === 'queued' && t.ready > tick)) {
      // Stop before any more completions or admissions, then drain late notifications.
      stopped = true
      startsAtStop = stats.advisorStarts + stats.writes
      for (const t of tasks) {
        if (t.state === 'queued' || t.state === 'running') {
          if (t.state === 'queued' && t.attempts) stats.retriesCancelled++
          t.state = 'cancelled'
          remaining--
        }
      }
    }
    for (const t of running) {
      if (t.finish !== tick) continue
      if (stopped) {
        assert.equal(t.state, 'cancelled')
        stats.lateIgnored++
        continue
      }
      const permanent = scenario === 'dependencyFailure' && t.id === 2
      // A synchronized burst at startup and periodically thereafter. Transient
      // faults clear by attempt three. Only the permanent fault exhausts retries.
      const transient = scenario !== 'normal' && t.attempts < limits.attempts &&
        (tick % 47 <= 4 || random(12) === 0)
      if (t.lane !== 'writer' && (permanent || transient)) {
        stats.rateLimits++
        t.ready = tick + 3 + random(5)
        cooldown[t.lane] = Math.max(cooldown[t.lane], t.ready)
        if (t.attempts < limits.attempts) {
          t.state = 'queued'
          continue
        }
        t.state = 'failed'
      } else {
        t.state = 'done'
        if (t.stage === 'resume') stats.resumes++
      }
      remaining--
    }
    running = running.filter(t => t.finish > tick)
    if (stopped) {
      assert.equal(remaining, 0)
      continue
    }

    // No permit is held for a queued retry, unanswered question or pending input.
    const active = { chatgpt: 0, antigravity: 0, writer: 0 }
    for (const t of running) active[t.lane]++
    for (const t of tasks) {
      if (t.state !== 'queued') continue
      if (t.deps.some(d => ['failed', 'blocked'].includes(tasks[d].state))) {
        assert.equal(t.attempts, 0)
        t.state = 'blocked'
        remaining--
        continue
      }
      if (tick < Math.max(t.ready, cooldown[t.lane]) || active[t.lane] >= limits[t.lane]) continue
      if (t.lane !== 'writer' && active.chatgpt + active.antigravity >= limits.advisors) continue
      if (!t.deps.every(d => tasks[d].state === 'done')) continue
      if (t.stage === 'resume') {
        const [ask, answer] = t.deps.map(d => tasks[d])
        assert.equal(ask.lane, t.lane)
        assert.notEqual(answer.lane, t.lane)
        assert.ok(ask.finish < answer.finish && answer.finish <= tick)
      }
      if (t.attempts++) stats.retries++
      assert.ok(t.attempts <= limits.attempts)
      if (t.lane === 'writer') {
        assert.equal(t.attempts, 1)
        stats.writes++
      } else stats.advisorStarts++
      t.state = 'running'
      t.finish = tick + 1 + random(4)
      running.push(t)
      active[t.lane]++
    }
    active.advisors = active.chatgpt + active.antigravity
    for (const lane of [...lanes, 'advisors']) {
      assert.ok(active[lane] <= limits[lane])
      peak[lane] = Math.max(peak[lane], active[lane])
    }
    assert.equal(running.length, active.writer + active.advisors)
  }
  assert.equal(remaining, 0, 'Stalled graph or deadline exceeded')
  assert.equal(running.length, 0)
  const counts = { done: 0, failed: 0, blocked: 0, cancelled: 0 }
  for (const task of tasks) {
    assert.ok(Object.hasOwn(counts, task.state))
    counts[task.state]++
  }
  if (scenario === 'cancel') {
    assert.ok(stopped && counts.cancelled > 0 && stats.lateIgnored > 0 && stats.retriesCancelled > 0)
    assert.equal(stats.advisorStarts + stats.writes, startsAtStop)
  } else {
    const fault = Number(scenario === 'dependencyFailure')
    assert.deepEqual(counts, { done: size - 7 * fault, failed: fault, blocked: 6 * fault, cancelled: 0 })
    if (fault) {
      assert.equal(tasks[2].state, 'failed')
      assert.equal(tasks[2].attempts, limits.attempts)
      assert.equal(tasks[6].state, 'blocked')
    }
    assert.equal(stats.writes, size / stages.length - fault)
    assert.equal(stats.resumes, stats.writes)
    assert.equal(stats.rateLimits, stats.retries + fault)
    assert.equal(stats.retries > 0, scenario !== 'normal')
    assert.equal(stats.advisorStarts + stats.writes, counts.done + counts.failed + stats.retries)
  }
  return { ...counts, ...stats, peak }
}

const broken = graph(10, 1)
broken[2].deps.push(3)
assert.throws(() => validate(broken), /cycle/)
broken[2].deps = [10]
assert.throws(() => validate(broken), /Unresolved/)
const results = []
for (const size of [100, 1000]) {
  for (const scenario of scenarios) {
    const runs = Array.from({ length: seeds }, (_, i) => simulate(size, i + 1, scenario))
    const ranges = {}
    for (const key of Object.keys(runs[0]).filter(k => k !== 'peak')) {
      const samples = runs.map(r => r[key])
      ranges[key] = [Math.min(...samples), Math.max(...samples)]
    }
    const peaks = Object.fromEntries(Object.keys(runs[0].peak).map(k => [k, Math.max(...runs.map(r => r.peak[k]))]))
    results.push({ size, scenario, ranges, peaks })
  }
}

console.log(JSON.stringify({
  scope: 'Offline scheduler simulation. No provider calls, live workspace changes or quality measurements.',
  units: 'Each graph has 10-stage independent groups. Each range is [minimum, maximum] across seeds. Time is abstract ticks.',
  assumptions: 'Stages take 1 to 4 ticks. Throttling imposes 3 to 7 ticks of provider cooldown. Transient bursts clear by attempt three. One permanent helper failure blocks six descendants. Cancellation races inflight completions during backoff.',
  limits, seedsPerScenario: seeds, runsPassed: results.length * seeds,
  guards: ['cycle rejected', 'unknown prerequisite rejected', 'no deadline exhaustion', 'no duplicate writer', 'late results ignored'],
  results
}, null, 2))
