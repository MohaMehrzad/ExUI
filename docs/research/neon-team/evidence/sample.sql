-- Read-only aggregate snapshot of stored reports in the observed time window.
-- No transcript, message, report body, project path or ID is returned.
WITH runs AS (
 SELECT value AS r, substr(key,10,36) AS sessionKey
 FROM kv WHERE key GLOB 'team:run:*'
 AND json_extract(value,'$.startedAt') BETWEEN 1797957870787 AND 1797975339201
), records AS (
 SELECT json_extract(r,'$.phase') phase, json_extract(r,'$.options.lead') lead,
        json_extract(r,'$.options.limit') ceiling, sessionKey,
        json_array_length(r,'$.agents') n, json_array_length(r,'$.sharedFiles') files,
        json_extract(r,'$.options.shareMentions') sharing,
        json_array_length(r,'$.options.workers') pinned, json_array_length(r,'$.warnings') warnings,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE substr(json_extract(value,'$.output'),-13)='… [truncated]') clipped,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE json_extract(value,'$.role')='review') reviews,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE json_extract(value,'$.model') GLOB 'gpt-*') gpt,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE json_extract(value,'$.model') GLOB 'gemini-*') gemini,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE json_extract(value,'$.model') GLOB 'claude-*') claude,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE json_extract(value,'$.used')=1) used,
        (SELECT count(*) FROM json_each(r,'$.agents') WHERE json_extract(value,'$.helpful') IS NOT NULL) votes
 FROM runs
)
SELECT phase,lead,ceiling,count(distinct sessionKey) sessions,count(*) turns,
       (SELECT count(distinct sessionKey) FROM runs) allSessions,
       sum(n=1) one,sum(n=2) two,sum(n=3) three,sum(n=4) four,sum(n=5) five,sum(n=6) six,
       sum(n) assignments,sum(gpt) gpt,sum(gemini) gemini,sum(claude) claude,
       sum(files) files,sum(sharing) sharingOn,sum(pinned) pinned,sum(clipped) clipped,
       sum(clipped>0) affectedTurns,sum(reviews>0) reviewTurns,sum(clipped>0 AND reviews>0) both,
       sum(warnings) warnings,sum(used) leadMarkedUsed,sum(votes) userVotes
FROM records GROUP BY phase,lead,ceiling ORDER BY phase,lead,ceiling;
