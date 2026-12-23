const snapshot = {
  "gpt": {
    "gpt-6.3-astra": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra",
      "persistent"
    ],
    "gpt-6.2-astra": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra"
    ],
    "gpt-6.2-sol": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra"
    ],
    "gpt-6.1-terra": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra"
    ],
    "gpt-6.1-sol": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra"
    ],
    "gpt-6-astra": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra"
    ],
    "gpt-6-sol": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max",
      "ultra"
    ],
    "gpt-6-luna": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max"
    ],
    "gpt-5.6-luna": [
      "low",
      "medium",
      "high",
      "xhigh",
      "max"
    ]
  },
  "sample": [
    {
      "phase": "complete",
      "lead": "astra",
      "ceiling": 6,
      "sessions": 2,
      "turns": 15,
      "allSessions": 2,
      "one": 11,
      "two": 1,
      "three": 0,
      "four": 1,
      "five": 1,
      "six": 1,
      "assignments": 28,
      "gpt": 3,
      "gemini": 17,
      "claude": 8,
      "files": 0,
      "sharingOn": 0,
      "pinned": 0,
      "clipped": 13,
      "affectedTurns": 4,
      "reviewTurns": 4,
      "both": 3,
      "warnings": 0,
      "leadMarkedUsed": 25,
      "userVotes": 0
    },
    {
      "phase": "stopped",
      "lead": "astra",
      "ceiling": 6,
      "sessions": 2,
      "turns": 6,
      "allSessions": 2,
      "one": 4,
      "two": 1,
      "three": 0,
      "four": 0,
      "five": 0,
      "six": 1,
      "assignments": 12,
      "gpt": 1,
      "gemini": 7,
      "claude": 4,
      "files": 0,
      "sharingOn": 0,
      "pinned": 0,
      "clipped": 4,
      "affectedTurns": 2,
      "reviewTurns": 2,
      "both": 2,
      "warnings": 0,
      "leadMarkedUsed": 0,
      "userVotes": 0
    }
  ],
  "memory": {
    "scope": "Offline reference policy with synthetic facts and simulated providers.",
    "limits": "Assumes trusted source labels, revision tracking and complete provenance. No disk, network, secret detection, real concurrency or model behavior tested.",
    "checksPassed": 21,
    "passed": [
      "ChatGPT receives the approved fact and a fully eligible summary",
      "Antigravity receives the approved fact and a fully eligible summary",
      "other profile blocks origin and descendants",
      "other project blocks origin and descendants",
      "other checkout blocks origin and descendants",
      "foreign source blocks origin and descendants",
      "expired at dispatch blocks origin and descendants",
      "changed source blocks origin and descendants",
      "missing source blocks origin and descendants",
      "private notebook blocks origin and descendants",
      "pending approval blocks origin and descendants",
      "deleted record blocks origin and descendants",
      "untrusted content blocks origin and descendants",
      "instruction record blocks origin and descendants",
      "revision replaced blocks origin and descendants",
      "consent revoked blocks origin and descendants",
      "policy changed and re-enabled blocks origin and descendants",
      "mixed lineage cannot broaden a grant",
      "cycle, missing parent and empty lineage are withheld",
      "two writers on revision one yield one proposal and a conflict",
      "a late write cannot resurrect a tombstone"
    ],
    "examples": {
      "ChatGPT": [
        {
          "id": "theme",
          "revision": 1,
          "quotedData": "Test builds use the blue theme."
        },
        {
          "id": "summary",
          "revision": 1,
          "quotedData": "Use blue for test builds."
        }
      ],
      "Antigravity": [
        {
          "id": "theme",
          "revision": 1,
          "quotedData": "Test builds use the blue theme."
        },
        {
          "id": "summary",
          "revision": 1,
          "quotedData": "Use blue for test builds."
        }
      ]
    }
  },
  "stress": {
    "scope": "Offline scheduler simulation. No provider calls, live workspace changes or quality measurements.",
    "units": "Each graph has 10-stage independent groups. Each range is [minimum, maximum] across seeds. Time is abstract ticks.",
    "assumptions": "Stages take 1 to 4 ticks. Throttling imposes 3 to 7 ticks of provider cooldown. Transient bursts clear by attempt three. One permanent helper failure blocks six descendants. Cancellation races inflight completions during backoff.",
    "limits": {
      "advisors": 6,
      "chatgpt": 3,
      "antigravity": 3,
      "writer": 1,
      "attempts": 3
    },
    "seedsPerScenario": 64,
    "runsPassed": 512,
    "guards": [
      "cycle rejected",
      "unknown prerequisite rejected",
      "no deadline exhaustion",
      "no duplicate writer",
      "late results ignored"
    ],
    "results": [
      {
        "size": 100,
        "scenario": "normal",
        "ranges": {
          "done": [
            100,
            100
          ],
          "failed": [
            0,
            0
          ],
          "blocked": [
            0,
            0
          ],
          "cancelled": [
            0,
            0
          ],
          "advisorStarts": [
            90,
            90
          ],
          "writes": [
            10,
            10
          ],
          "retries": [
            0,
            0
          ],
          "rateLimits": [
            0,
            0
          ],
          "resumes": [
            10,
            10
          ],
          "lateIgnored": [
            0,
            0
          ],
          "retriesCancelled": [
            0,
            0
          ],
          "ticks": [
            41,
            56
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 1
        }
      },
      {
        "size": 100,
        "scenario": "throttled",
        "ranges": {
          "done": [
            100,
            100
          ],
          "failed": [
            0,
            0
          ],
          "blocked": [
            0,
            0
          ],
          "cancelled": [
            0,
            0
          ],
          "advisorStarts": [
            101,
            121
          ],
          "writes": [
            10,
            10
          ],
          "retries": [
            11,
            31
          ],
          "rateLimits": [
            11,
            31
          ],
          "resumes": [
            10,
            10
          ],
          "lateIgnored": [
            0,
            0
          ],
          "retriesCancelled": [
            0,
            0
          ],
          "ticks": [
            70,
            137
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 1
        }
      },
      {
        "size": 100,
        "scenario": "dependencyFailure",
        "ranges": {
          "done": [
            93,
            93
          ],
          "failed": [
            1,
            1
          ],
          "blocked": [
            6,
            6
          ],
          "cancelled": [
            0,
            0
          ],
          "advisorStarts": [
            98,
            120
          ],
          "writes": [
            9,
            9
          ],
          "retries": [
            13,
            35
          ],
          "rateLimits": [
            14,
            36
          ],
          "resumes": [
            9,
            9
          ],
          "lateIgnored": [
            0,
            0
          ],
          "retriesCancelled": [
            0,
            0
          ],
          "ticks": [
            77,
            139
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 1
        }
      },
      {
        "size": 100,
        "scenario": "cancel",
        "ranges": {
          "done": [
            0,
            0
          ],
          "failed": [
            0,
            0
          ],
          "blocked": [
            0,
            0
          ],
          "cancelled": [
            100,
            100
          ],
          "advisorStarts": [
            6,
            6
          ],
          "writes": [
            0,
            0
          ],
          "retries": [
            0,
            0
          ],
          "rateLimits": [
            1,
            5
          ],
          "resumes": [
            0,
            0
          ],
          "lateIgnored": [
            1,
            5
          ],
          "retriesCancelled": [
            1,
            5
          ],
          "ticks": [
            2,
            4
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 0
        }
      },
      {
        "size": 1000,
        "scenario": "normal",
        "ranges": {
          "done": [
            1000,
            1000
          ],
          "failed": [
            0,
            0
          ],
          "blocked": [
            0,
            0
          ],
          "cancelled": [
            0,
            0
          ],
          "advisorStarts": [
            900,
            900
          ],
          "writes": [
            100,
            100
          ],
          "retries": [
            0,
            0
          ],
          "rateLimits": [
            0,
            0
          ],
          "resumes": [
            100,
            100
          ],
          "lateIgnored": [
            0,
            0
          ],
          "retriesCancelled": [
            0,
            0
          ],
          "ticks": [
            379,
            413
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 1
        }
      },
      {
        "size": 1000,
        "scenario": "throttled",
        "ranges": {
          "done": [
            1000,
            1000
          ],
          "failed": [
            0,
            0
          ],
          "blocked": [
            0,
            0
          ],
          "cancelled": [
            0,
            0
          ],
          "advisorStarts": [
            1027,
            1092
          ],
          "writes": [
            100,
            100
          ],
          "retries": [
            127,
            192
          ],
          "rateLimits": [
            127,
            192
          ],
          "resumes": [
            100,
            100
          ],
          "lateIgnored": [
            0,
            0
          ],
          "retriesCancelled": [
            0,
            0
          ],
          "ticks": [
            637,
            806
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 1
        }
      },
      {
        "size": 1000,
        "scenario": "dependencyFailure",
        "ranges": {
          "done": [
            993,
            993
          ],
          "failed": [
            1,
            1
          ],
          "blocked": [
            6,
            6
          ],
          "cancelled": [
            0,
            0
          ],
          "advisorStarts": [
            1024,
            1089
          ],
          "writes": [
            99,
            99
          ],
          "retries": [
            129,
            194
          ],
          "rateLimits": [
            130,
            195
          ],
          "resumes": [
            99,
            99
          ],
          "lateIgnored": [
            0,
            0
          ],
          "retriesCancelled": [
            0,
            0
          ],
          "ticks": [
            666,
            806
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 1
        }
      },
      {
        "size": 1000,
        "scenario": "cancel",
        "ranges": {
          "done": [
            0,
            0
          ],
          "failed": [
            0,
            0
          ],
          "blocked": [
            0,
            0
          ],
          "cancelled": [
            1000,
            1000
          ],
          "advisorStarts": [
            6,
            6
          ],
          "writes": [
            0,
            0
          ],
          "retries": [
            0,
            0
          ],
          "rateLimits": [
            1,
            5
          ],
          "resumes": [
            0,
            0
          ],
          "lateIgnored": [
            1,
            5
          ],
          "retriesCancelled": [
            1,
            5
          ],
          "ticks": [
            2,
            4
          ]
        },
        "peaks": {
          "advisors": 6,
          "chatgpt": 3,
          "antigravity": 3,
          "writer": 0
        }
      }
    ]
  },
  "agy": [
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
    "gemini-4-neon-medium",
    "gemini-4-neon-low",
    "gemini-4-carbon-medium",
    "gemini-4-carbon-high",
    "gemini-4-carbon-low",
    "gemini-helium-high",
    "gemini-helium-xhigh",
    "gemini-helium-medium",
    "gemini-helium-low",
    "gemini-4-hydrogen-high",
    "gemini-4-hydrogen-xhigh",
    "gemini-4-hydrogen-medium",
    "gemini-4-hydrogen-low",
    "gemini-pro-orchestrator-neon",
    "gemini-pro-orchestrator",
    "claude-opus-5-5-low",
    "claude-opus-5-5-medium",
    "claude-opus-5-5-high",
    "claude-sonnet-5-5-low",
    "claude-sonnet-5-5-medium",
    "claude-sonnet-5-5-high"
  ]
}
