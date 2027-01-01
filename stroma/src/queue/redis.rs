use super::{Counts, Job, Options, QueueError};
use crate::db::Clock;
use crate::redis::Redis;

// Each step is one Lua script, so two workers never get the same job.
// `due:{queue}` orders ids by priority once their moment arrives; `later:{queue}` orders them by moment.
// A running job is in `later` too, at the end of its lease, which is how it comes back if its worker dies.

const ADD: &str = "
local u = ARGV[7]
if u ~= '' and not redis.call('SET', KEYS[1]..'unique:'..u, '1', 'NX') then return 0 end
local id = redis.call('INCR', KEYS[1]..'id')
redis.call('HSET', KEYS[1]..'job:'..id, 'queue', ARGV[1], 'kind', ARGV[2], 'args', ARGV[3], 'priority', ARGV[4], 'max', ARGV[5], 'attempt', 0, 'state', 'waiting', 'unique', u)
redis.call('ZADD', KEYS[1]..'later:'..ARGV[1], ARGV[6], id)
redis.call('HINCRBY', KEYS[1]..'counts', 'waiting', 1)
return 1
";

const TAKE: &str = "
for i = 3, #ARGV do
  local q = ARGV[i]
  local late = redis.call('ZRANGEBYSCORE', KEYS[1]..'later:'..q, '-inf', ARGV[1], 'LIMIT', 0, 500)
  for _, id in ipairs(late) do
    redis.call('ZREM', KEYS[1]..'later:'..q, id)
    redis.call('ZADD', KEYS[1]..'due:'..q, redis.call('HGET', KEYS[1]..'job:'..id, 'priority') * 1000000000000 + id, id)
  end
  local first = redis.call('ZPOPMIN', KEYS[1]..'due:'..q)
  if first[1] then
    local k = KEYS[1]..'job:'..first[1]
    if redis.call('HGET', k, 'state') == 'waiting' then
      redis.call('HINCRBY', KEYS[1]..'counts', 'waiting', -1)
      redis.call('HINCRBY', KEYS[1]..'counts', 'running', 1)
    end
    redis.call('HSET', k, 'state', 'running')
    local n = redis.call('HINCRBY', k, 'attempt', 1)
    local t = redis.call('HINCRBY', k, 'turn', 1)
    redis.call('ZADD', KEYS[1]..'later:'..q, ARGV[1] + ARGV[2], first[1])
    local v = redis.call('HMGET', k, 'queue', 'kind', 'args', 'max')
    return {first[1], v[1], v[2], v[3], tostring(n), v[4], tostring(t)}
  end
end
return {}
";

// ARGV: id, turn, what to do, moment, reason. Only the worker with the last turn may close a job.
const CLOSE: &str = "
local k = KEYS[1]..'job:'..ARGV[1]
if redis.call('HGET', k, 'turn') ~= ARGV[2] or redis.call('HGET', k, 'state') ~= 'running' then return 0 end
local v = redis.call('HMGET', k, 'queue', 'unique')
redis.call('ZREM', KEYS[1]..'later:'..v[1], ARGV[1])
redis.call('ZREM', KEYS[1]..'due:'..v[1], ARGV[1])
redis.call('HINCRBY', KEYS[1]..'counts', 'running', -1)
if ARGV[3] ~= 'waiting' and v[2] ~= '' then redis.call('DEL', KEYS[1]..'unique:'..v[2]) end
if ARGV[3] == 'done' then redis.call('DEL', k) return 1 end
redis.call('HSET', k, 'state', ARGV[3], 'error', ARGV[5])
redis.call('HINCRBY', KEYS[1]..'counts', ARGV[3], 1)
if ARGV[3] == 'waiting' then redis.call('ZADD', KEYS[1]..'later:'..v[1], ARGV[4], ARGV[1])
else redis.call('SADD', KEYS[1]..'failed', ARGV[1]) end
return 1
";

const RETRY: &str = "
local n = 0
for _, id in ipairs(redis.call('SMEMBERS', KEYS[1]..'failed')) do
  local k = KEYS[1]..'job:'..id
  local v = redis.call('HMGET', k, 'queue', 'unique')
  if v[2] == '' or redis.call('SET', KEYS[1]..'unique:'..v[2], '1', 'NX') then
    redis.call('SREM', KEYS[1]..'failed', id)
    redis.call('HSET', k, 'state', 'waiting', 'attempt', 0)
    redis.call('ZADD', KEYS[1]..'later:'..v[1], ARGV[1], id)
    redis.call('HINCRBY', KEYS[1]..'counts', 'failed', -1)
    redis.call('HINCRBY', KEYS[1]..'counts', 'waiting', 1)
    n = n + 1
  end
end
return n
";

const RENEW: &str = "
local k = KEYS[1]..'job:'..ARGV[1]
if redis.call('HGET', k, 'turn') ~= ARGV[2] or redis.call('HGET', k, 'state') ~= 'running' then return 0 end
redis.call('ZADD', KEYS[1]..'later:'..redis.call('HGET', k, 'queue'), 'XX', ARGV[3], ARGV[1])
return 1
";

impl From<redis::RedisError> for QueueError {
    fn from(e: redis::RedisError) -> Self {
        Self(e.to_string())
    }
}

async fn script<T: redis::FromRedisValue>(r: &Redis, code: &str, args: &[String]) -> Result<T, QueueError> {
    let script = redis::Script::new(code);
    let mut call = script.key(r.key("jobs:"));
    for a in args {
        call.arg(a);
    }
    Ok(call.invoke_async(&mut r.connection()).await?)
}

pub async fn add(r: &Redis, c: &Clock, kind: &str, args: &str, o: &Options) -> Result<bool, QueueError> {
    let at = (c.now() + o.delay).to_string();
    let n: i64 =
        script(r, ADD, &[o.queue.clone(), kind.into(), args.into(), o.priority.to_string(), o.max_attempts.to_string(), at, o.key(kind).unwrap_or_default()])
            .await?;
    Ok(n > 0)
}

pub async fn take(r: &Redis, c: &Clock, queues: &[String], lease: i64) -> Result<Option<Job>, QueueError> {
    let args: Vec<String> = [c.now().to_string(), lease.to_string()].into_iter().chain(queues.iter().cloned()).collect();
    let v: Vec<String> = script(r, TAKE, &args).await?;
    let [id, queue, kind, args, attempt, max, turn] = v.as_slice() else { return Ok(None) };
    let n = |s: &String| s.parse::<i64>().unwrap_or(0);
    Ok(Some(Job { id: n(id), queue: queue.clone(), kind: kind.clone(), args: args.clone(), attempt: n(attempt), max_attempts: n(max), turn: n(turn) }))
}

pub async fn renew(r: &Redis, c: &Clock, job: &Job, lease: i64) -> Result<bool, QueueError> {
    let n: i64 = script(r, RENEW, &[job.id.to_string(), job.turn.to_string(), (c.now() + lease).to_string()]).await?;
    Ok(n > 0)
}

pub async fn done(r: &Redis, _: &Clock, job: &Job) -> Result<(), QueueError> {
    script::<i64>(r, CLOSE, &[job.id.to_string(), job.turn.to_string(), "done".into(), String::new(), String::new()]).await.map(drop)
}

pub async fn put_back(r: &Redis, c: &Clock, job: &Job, wait: Option<i64>, why: &str) -> Result<bool, QueueError> {
    let state = if wait.is_some() { "waiting" } else { "failed" };
    let at = c.now() + wait.unwrap_or(0);
    script::<i64>(r, CLOSE, &[job.id.to_string(), job.turn.to_string(), state.into(), at.to_string(), why.into()]).await.map(|n| n > 0)
}

pub async fn counts(r: &Redis, _: &Clock) -> Result<Counts, QueueError> {
    let v: Vec<Option<i64>> = redis::cmd("HMGET").arg(r.key("jobs:counts")).arg(&["waiting", "running", "failed"]).query_async(&mut r.connection()).await?;
    let n = |i: usize| v.get(i).copied().flatten().unwrap_or(0);
    Ok(Counts { waiting: n(0), running: n(1), failed: n(2) })
}

pub async fn retry_failed(r: &Redis, c: &Clock) -> Result<i64, QueueError> {
    script(r, RETRY, &[c.now().to_string()]).await
}
