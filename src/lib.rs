mod adaptive;
pub mod kernel;
use adaptive::{Adaptive,Predictor};
use axum::{
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::{Semaphore, OwnedSemaphorePermit};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Workload { Neighbors, TwoHop, ThreeHop, Degree }
impl Workload {
    pub fn query(self) -> &'static str {
        match self {
            Self::Neighbors => "MATCH (a {id: $src})-[:FOLLOWS]->(b) RETURN b.id AS id ORDER BY id LIMIT $limit",
            Self::TwoHop => "MATCH (a {id: $src})-[:FOLLOWS*1..2]->(b) RETURN DISTINCT b.id AS id ORDER BY id LIMIT $limit",
            Self::ThreeHop => "MATCH (a {id: $src})-[:FOLLOWS*1..3]->(b) RETURN DISTINCT b.id AS id ORDER BY id LIMIT $limit",
            Self::Degree => "MATCH (a {id: $src})-[:FOLLOWS]->(b) RETURN count(*) AS n",
        }
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Consistency { #[default] Fresh, Causal, BoundedStale }

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    pub workload: Workload,
    pub src: u64,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub consistency: Consistency,
    #[serde(default)]
    pub prefetch: Vec<u64>,
    #[serde(default)]
    pub bookmark: Option<String>,
}
fn default_limit() -> u32 { 100 }
impl ReadRequest {
    fn valid(&self) -> bool {
        self.src <= i64::MAX as u64 && (1..=500).contains(&self.limit)
            && self.prefetch.len() <= 4 && self.prefetch.iter().all(|x| *x <= i64::MAX as u64)
            && (self.prefetch.is_empty() || self.consistency == Consistency::BoundedStale)
            && self.bookmark.as_ref().map_or(true,|b| !b.is_empty() && b.len()<=4096 && self.consistency!=Consistency::BoundedStale)
    }
    fn key(&self) -> Key { Key(self.workload, self.src, self.limit) }
    fn body(&self, cell: &str) -> Value {
        let params = if self.workload == Workload::Degree { json!({"src":self.src}) }
        else { json!({"src":self.src,"limit":self.limit}) };
        let mut body=json!({"cell_id":cell,"query":self.workload.query(),"parameters":params,"consistency":if self.consistency==Consistency::Fresh {"strong"}else{"causal"}});
        if let Some(b)=&self.bookmark{body["bookmark"]=json!(b);}
        body
    }
}
#[derive(Clone, Copy, Hash, PartialEq, Eq, Debug, Ord, PartialOrd)]
struct Key(Workload, u64, u32);
struct Entry { value: Value, at: Instant, generation: u64 }
struct Cache { map: HashMap<Key, Entry>, fifo: VecDeque<Key>, capacity: usize, ttl: Duration }
impl Cache {
    fn new(capacity: usize, ttl: Duration) -> Self {
        Self { map: HashMap::new(), fifo: VecDeque::new(), capacity, ttl }
    }
    fn get(&mut self, k: Key, gen: u64) -> Option<(Value,u128)> {
        let e = self.map.get(&k)?;
        if e.generation == gen && e.at.elapsed() < self.ttl {
            Some((e.value.clone(), e.at.elapsed().as_millis()))
        } else { self.map.remove(&k); self.fifo.retain(|x| *x != k); None }
    }
    fn put(&mut self, k: Key, v: Value, gen: u64) {
        if self.capacity == 0 { return; }
        self.fifo.retain(|x| *x != k);
        while self.map.len() >= self.capacity && !self.map.contains_key(&k) {
            if let Some(old) = self.fifo.pop_front() { self.map.remove(&old); } else { break; }
        }
        self.fifo.push_back(k);
        self.map.insert(k, Entry { value: v, at: Instant::now(), generation: gen });
    }
    fn clear(&mut self) { self.map.clear(); self.fifo.clear(); }
}
#[derive(Default, Clone, Serialize)]
struct Stats { requests: u64, upstream: u64, hits: u64, errors: u64, prefetches: u64, ewma_ms: f64 }
#[derive(Default)]
struct Policy { stats: HashMap<Workload, Stats>, seen: HashMap<Key,u32> }
impl Policy {
    fn observe(&mut self, k: Key) -> u32 {
        if self.seen.len() >= 8192 && !self.seen.contains_key(&k) { self.seen.clear(); }
        let n = self.seen.entry(k).or_default();
        *n = n.saturating_add(1);
        let count = *n;
        let s = self.stats.entry(k.0).or_default();
        s.requests += 1;
        count
    }
    fn record(&mut self, w: Workload, ms: f64, ok: bool, prefetch: bool) {
        let s = self.stats.entry(w).or_default();
        s.upstream += 1;
        if prefetch { s.prefetches += 1; }
        if !ok { s.errors += 1; }
        else { s.ewma_ms = if s.ewma_ms == 0.0 { ms } else { 0.8*s.ewma_ms+0.2*ms }; }
    }
}
#[derive(Clone)]
pub struct Config {
    pub upstream: String, pub upstream_token: String, pub gateway_token: String,
    pub namespace: String, pub graph: String, pub cell: String,
    pub cache_entries: usize, pub ttl: Duration, pub timeout: Duration,
    pub concurrency: usize, pub prefetch_enabled: bool, pub writes_enabled: bool,
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        let u = url::Url::parse(&self.upstream).map_err(|_| "invalid upstream")?;
        let loopback = matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(u.scheme()=="https" || (u.scheme()=="http" && loopback)) ||
            !u.username().is_empty() || u.password().is_some() || u.query().is_some() ||
            u.fragment().is_some() || u.path() != "/" { return Err("upstream must be HTTPS or loopback HTTP origin".into()); }
        if [&self.namespace,&self.graph,&self.cell].iter().any(|s| s.is_empty() || s.len()>128 ||
            !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) {
            return Err("invalid graph scope".into());
        }
        if self.gateway_token.len()<32 || self.upstream_token.is_empty() || self.concurrency==0 ||
            self.concurrency>512 || self.cache_entries>2048 || self.ttl>Duration::from_secs(60) ||
            self.timeout.is_zero() || self.timeout>Duration::from_secs(120) {
            return Err("invalid limits or token".into());
        }
        Ok(())
    }
}
pub struct App {
    cfg: Config, client: reqwest::Client, cache: Mutex<Cache>, policy: Mutex<Policy>,
    generation: AtomicU64, inflight_writes: AtomicU64,
    adaptive: Mutex<Adaptive<Key>>, predictor: Mutex<Predictor<Key>>, predictive_prefetch: bool,
    slots: Arc<Semaphore>, background: Arc<Semaphore>, rejected: AtomicU64,
}
type Shared = Arc<App>;
#[derive(Debug)]
struct ApiError(StatusCode, &'static str);
impl IntoResponse for ApiError {
    fn into_response(self)->Response { (self.0,Json(json!({"error":self.1}))).into_response() }
}
fn authorize(a: &App,h:&HeaderMap)->Result<(),ApiError>{
    let token=h.get("authorization").and_then(|v|v.to_str().ok()).and_then(|s|s.strip_prefix("Bearer ")).unwrap_or("");
    if bool::from(token.as_bytes().ct_eq(a.cfg.gateway_token.as_bytes())) { Ok(()) }
    else { Err(ApiError(StatusCode::UNAUTHORIZED,"unauthorized")) }
}
pub fn router(cfg: Config) -> Result<Router,String> {
    cfg.validate()?;
    let client = reqwest::Client::builder().timeout(cfg.timeout)
        .redirect(reqwest::redirect::Policy::none()).build().map_err(|e|e.to_string())?;
    let a = Arc::new(App { cache: Mutex::new(Cache::new(cfg.cache_entries,cfg.ttl)),
        policy: Mutex::new(Policy::default()), generation: AtomicU64::new(0),
        inflight_writes: AtomicU64::new(0), slots: Arc::new(Semaphore::new(cfg.concurrency)),
        background: Arc::new(Semaphore::new(2)), rejected: AtomicU64::new(0),
        adaptive: Mutex::new(Adaptive::new(std::env::var("AUTO_TUNE").as_deref()==Ok("true"),cfg.cache_entries,cfg.ttl)), predictor: Mutex::new(Predictor::new()), predictive_prefetch:std::env::var("PREDICTIVE_PREFETCH").as_deref()==Ok("true"), cfg, client });
    Ok(Router::new().route("/healthz",get(health)).route("/readyz",get(ready))
        .route("/v1/read",post(read)).route("/v1/reads",post(batch_read)).route("/v1/edges",post(write))
        .route("/v1/policy",get(policy)).route("/metrics",get(metrics))
        .layer(DefaultBodyLimit::max(128*1024)).with_state(a))
}
async fn health()->Json<Value>{Json(json!({"status":"ok"}))}
async fn ready(State(a):State<Shared>)->Result<Json<Value>,ApiError>{
    let res=a.client.get(format!("{}/healthz",a.cfg.upstream.trim_end_matches('/')))
        .bearer_auth(&a.cfg.upstream_token).send().await
        .map_err(|_|ApiError(StatusCode::SERVICE_UNAVAILABLE,"upstream unreachable"))?;
    if !res.status().is_success(){return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE,"upstream unavailable"));}
    Ok(Json(json!({"status":"reachable"})))
}
fn permit(a:&App)->Result<OwnedSemaphorePermit,ApiError>{
    a.slots.clone().try_acquire_owned().map_err(|_|{
        a.rejected.fetch_add(1,Ordering::Relaxed);
        ApiError(StatusCode::TOO_MANY_REQUESTS,"concurrency limit")
    })
}
async fn upstream(a:&App,body:Value)->Result<Value,ApiError>{
    let mut r=a.client.post(format!("{}/v1/graphs/{}/query",a.cfg.upstream.trim_end_matches('/'),a.cfg.graph))
        .bearer_auth(&a.cfg.upstream_token).header("X-Graph-Namespace",&a.cfg.namespace)
        .json(&body).send().await.map_err(|e| if e.is_timeout(){
            ApiError(StatusCode::GATEWAY_TIMEOUT,"upstream timeout; write outcome may be unknown")
        }else{ApiError(StatusCode::BAD_GATEWAY,"upstream transport failure")})?;
    if !r.status().is_success(){
        return Err(ApiError(if r.status().as_u16()==429 {StatusCode::TOO_MANY_REQUESTS}
            else {StatusCode::BAD_GATEWAY},"upstream rejected request"));
    }
    let mut bytes=Vec::new();
    while let Some(chunk)=r.chunk().await.map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"incomplete upstream response"))?{
        if bytes.len()+chunk.len()>1024*1024{return Err(ApiError(StatusCode::BAD_GATEWAY,"response exceeds 1 MiB"));}
        bytes.extend_from_slice(&chunk);
    }
    let v:Value=serde_json::from_slice(&bytes).map_err(|_|ApiError(StatusCode::BAD_GATEWAY,"invalid upstream JSON"))?;
    if v.get("error").is_some() || !v.get("rows").is_some_and(Value::is_array) ||
        !v.get("columns").is_some_and(Value::is_array){
        return Err(ApiError(StatusCode::BAD_GATEWAY,"unexpected upstream envelope"));
    }
    Ok(v)
}
fn cacheable(v:&Value)->bool{
    v.get("next_cursor").is_some_and(Value::is_null) && v.get("bookmark").is_some_and(Value::is_string)
        && v.to_string().len()<=32*1024
}
async fn fetch(a:&App,r:&ReadRequest,recurring:bool,prefetch:bool)->Result<Value,ApiError>{
    let _p=permit(a)?;
    let gen=a.generation.load(Ordering::SeqCst);
    let started=Instant::now();
    let result=upstream(a,r.body(&a.cfg.cell)).await;
    a.policy.lock().unwrap().record(r.workload,started.elapsed().as_secs_f64()*1000.0,result.is_ok(),prefetch);
    if !prefetch && r.consistency==Consistency::BoundedStale {a.adaptive.lock().unwrap().outcome(result.is_ok());}
    if let Ok(v)=&result{
        if recurring && r.consistency==Consistency::BoundedStale && cacheable(v) {
            let mut c=a.cache.lock().unwrap();
            if a.generation.load(Ordering::SeqCst)==gen && a.inflight_writes.load(Ordering::SeqCst)==0 {
                c.put(r.key(),v.clone(),gen);
            }
        }
    }
    result
}
async fn read(State(a):State<Shared>,headers:HeaderMap,Json(r):Json<ReadRequest>)->Result<Json<Value>,ApiError>{
    authorize(&a,&headers)?;
    if !r.valid(){return Err(ApiError(StatusCode::BAD_REQUEST,"invalid read limits"));}
    let count=a.policy.lock().unwrap().observe(r.key());
    let recurring=if r.consistency==Consistency::BoundedStale {
        let mut adapt=a.adaptive.lock().unwrap(); adapt.observe(r.key(),count); count>=adapt.threshold
    }else{false};
    let mut predicted=Vec::new();
    if r.consistency==Consistency::BoundedStale && a.predictive_prefetch {
        let mut p=a.predictor.lock().unwrap();p.observe(r.key());predicted=p.predict(r.key());
    }
    if r.consistency==Consistency::BoundedStale && a.inflight_writes.load(Ordering::SeqCst)==0{
        let hit=a.cache.lock().unwrap().get(r.key(),a.generation.load(Ordering::SeqCst));
        if let Some((v,age))=hit{
            a.policy.lock().unwrap().stats.entry(r.workload).or_default().hits+=1;
            return Ok(Json(json!({"source":"cache","cache_age_ms":age,"data":v})));
        }
    }
    let v=fetch(&a,&r,recurring,false).await?;
    if a.cfg.prefetch_enabled && recurring && r.consistency==Consistency::BoundedStale {
        // Explicit caller hints only; no speculative arbitrary Cypher.
        let mut candidates=r.prefetch.iter().map(|id|Key(r.workload,*id,r.limit)).collect::<Vec<_>>();
        candidates.extend(predicted);candidates.sort();candidates.dedup();
        for k in candidates.into_iter().filter(|x|*x!=r.key()).take(4){
            if let Ok(bg)=a.background.clone().try_acquire_owned(){
                let a2=a.clone(); let mut next=r.clone(); next.workload=k.0; next.src=k.1;next.limit=k.2; next.prefetch.clear();
                tokio::spawn(async move{
                    let _bg=bg;
                    let present=a2.cache.lock().unwrap().get(next.key(),a2.generation.load(Ordering::SeqCst)).is_some();
                    if !present { let _=fetch(&a2,&next,true,true).await; }
                });
            }
        }
    }
    Ok(Json(json!({"source":"upstream","cache_age_ms":0,"data":v})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadBatch{reads:Vec<ReadRequest>}
async fn batch_read(State(a):State<Shared>,h:HeaderMap,Json(b):Json<ReadBatch>)->Result<Json<Value>,ApiError>{
    authorize(&a,&h)?;
    if b.reads.is_empty()||b.reads.len()>16||b.reads.iter().any(|r|!r.valid()){
        return Err(ApiError(StatusCode::BAD_REQUEST,"batch requires 1-16 valid reads"));
    }
    let mut jobs=tokio::task::JoinSet::new();
    let n=b.reads.len();
    for(i,r)in b.reads.into_iter().enumerate(){
        let a=a.clone();let h=h.clone();
        jobs.spawn(async move{(i,read(State(a),h,Json(r)).await)});
    }
    let mut results=vec![Value::Null;n];
    while let Some(job)=jobs.join_next().await{
        let(i,result)=job.map_err(|_|ApiError(StatusCode::INTERNAL_SERVER_ERROR,"batch task failed"))?;
        results[i]=match result{Ok(Json(v))=>json!({"ok":true,"result":v}),Err(e)=>json!({"ok":false,"status":e.0.as_u16(),"error":e.1})};
    }
    Ok(Json(json!({"snapshot_semantics":"independent per query; not a shared snapshot","results":results})))
}
#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
struct Edge { src:u64,dst:u64 }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch { rows:Vec<Edge> }
struct WriteGuard(Shared);
impl WriteGuard {
    fn begin(a:Shared)->Self {
        a.inflight_writes.fetch_add(1,Ordering::SeqCst);
        a.generation.fetch_add(1,Ordering::SeqCst);
        a.cache.lock().unwrap().clear(); Self(a)
    }
}
impl Drop for WriteGuard {
    fn drop(&mut self){
        self.0.generation.fetch_add(1,Ordering::SeqCst);
        self.0.cache.lock().unwrap().clear();
        self.0.inflight_writes.fetch_sub(1,Ordering::SeqCst);
    }
}
async fn write(State(a):State<Shared>,h:HeaderMap,Json(b):Json<Batch>)->Result<Json<Value>,ApiError>{
    authorize(&a,&h)?;
    if !a.cfg.writes_enabled{return Err(ApiError(StatusCode::FORBIDDEN,"writes disabled"));}
    if b.rows.is_empty() || b.rows.len()>1024 || b.rows.iter().any(|e|e.src>i64::MAX as u64||e.dst>i64::MAX as u64){
        return Err(ApiError(StatusCode::BAD_REQUEST,"invalid batch"));
    }
    let _p=permit(&a)?;
    let _guard=WriteGuard::begin(a.clone());
    let v=upstream(&a,json!({"cell_id":a.cfg.cell,"query":"UNWIND $rows AS row CREATE (a {id: row.src})-[:FOLLOWS]->(b {id: row.dst})","parameters":{"rows":b.rows}})).await?;
    Ok(Json(json!({"data":v})))
}
async fn policy(State(a):State<Shared>,h:HeaderMap)->Result<Json<Value>,ApiError>{
    authorize(&a,&h)?;
    let ad=a.adaptive.lock().unwrap();
    Ok(Json(json!({"workloads":a.policy.lock().unwrap().stats,
        "admission_threshold":ad.threshold,"shadow_hits":ad.last_hits,"promotions":ad.promotions,"rollbacks":ad.rollbacks,
        "prefetch_enabled":a.cfg.prefetch_enabled,"predictive_prefetch":a.predictive_prefetch,
        "ttl_ms":a.cfg.ttl.as_millis()})))
}
async fn metrics(State(a):State<Shared>,h:HeaderMap)->Result<String,ApiError>{
    authorize(&a,&h)?;
    let p=a.policy.lock().unwrap();
    let mut s=format!("# TYPE hydrascale_rejected_total counter\nhydrascale_rejected_total {}\n",a.rejected.load(Ordering::Relaxed));
    for (w,stats) in &p.stats{
        let label=format!("{:?}",w).to_lowercase();
        for (name,val) in [("requests",stats.requests),("upstream",stats.upstream),("cache_hits",stats.hits),("errors",stats.errors),("prefetches",stats.prefetches)]{
            s.push_str(&format!("hydrascale_{}_total{{workload=\"{}\"}} {}\n",name,label,val));
        }
        s.push_str(&format!("hydrascale_upstream_ewma_milliseconds{{workload=\"{}\"}} {}\n",label,stats.ewma_ms));
    }
    Ok(s)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn cache_generation_and_capacity(){
        let mut c=Cache::new(1,Duration::from_secs(1));
        let k=Key(Workload::Neighbors,1,10);
        c.put(k,json!({"x":1}),0); assert!(c.get(k,0).is_some()); assert!(c.get(k,1).is_none());
        c.put(k,json!(1),1); let other=Key(Workload::Neighbors,2,10);
        c.put(other,json!(2),1); assert!(c.get(k,1).is_none());
    }
    #[test] fn ttl_and_admission(){
        let k=Key(Workload::Degree,1,100); let mut p=Policy::default();
        assert_eq!(p.observe(k),1); assert_eq!(p.observe(k),2);
        let mut c=Cache::new(10,Duration::ZERO); c.put(k,json!(1),0); assert!(c.get(k,0).is_none());
    }
    #[test] fn only_complete_small_snapshots_cached(){
        assert!(!cacheable(&json!({"rows":[],"next_cursor":"next","bookmark":"x"})));
        assert!(cacheable(&json!({"rows":[],"next_cursor":null,"bookmark":"x"})));
        assert!(!cacheable(&json!({"rows":[]})));
    }
    #[test] fn fixed_templates_and_validation(){
        let mut r=ReadRequest{workload:Workload::TwoHop,src:7,limit:10,consistency:Consistency::Fresh,prefetch:vec![],bookmark:None};
        assert!(r.valid()); assert_eq!(r.body("cell-0")["parameters"]["src"],7);assert_eq!(r.body("cell-0")["consistency"],"strong");
        r.prefetch.push(8);assert!(!r.valid());r.prefetch.clear();r.limit=501;assert!(!r.valid());
    }
}
