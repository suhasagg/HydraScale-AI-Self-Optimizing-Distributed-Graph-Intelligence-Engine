use hydrascale::{router,Config};
use std::{env,time::Duration};
fn get(k:&str,d:&str)->String{env::var(k).unwrap_or_else(|_|d.to_owned())}
fn num(k:&str,d:u64)->Result<u64,Box<dyn std::error::Error>>{Ok(get(k,&d.to_string()).parse()?)}
#[tokio::main]
async fn main()->Result<(),Box<dyn std::error::Error>>{
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    let cfg=Config{
        upstream:get("HYDRA_URL","http://127.0.0.1:8443"),
        upstream_token:env::var("HYDRA_TOKEN")?,gateway_token:env::var("GATEWAY_TOKEN")?,
        namespace:get("HYDRA_NAMESPACE","default"),graph:get("HYDRA_GRAPH","default"),cell:get("HYDRA_CELL","cell-0"),
        cache_entries:num("CACHE_ENTRIES",512)? as usize,ttl:Duration::from_millis(num("CACHE_TTL_MS",3000)?),
        timeout:Duration::from_millis(num("UPSTREAM_TIMEOUT_MS",10000)?),
        concurrency:num("MAX_CONCURRENCY",32)? as usize,
        prefetch_enabled:get("ENABLE_PREFETCH","false").parse()?,
        writes_enabled:get("ENABLE_WRITES","false").parse()?,
    };
    let app=router(cfg).map_err(std::io::Error::other)?;
    let listener=tokio::net::TcpListener::bind(get("BIND","127.0.0.1:8080")).await?;
    tracing::info!(address=%listener.local_addr()?,"HydraScale listening");
    axum::serve(listener,app).with_graceful_shutdown(async {
        let ctrl=async { let _=tokio::signal::ctrl_c().await; };
        #[cfg(unix)]
        let term=async { if let Ok(mut s)=tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()){s.recv().await;}else{std::future::pending::<()>().await;} };
        #[cfg(not(unix))]
        let term=std::future::pending::<()>();
        tokio::select!{_ = ctrl=>{}, _ = term=>{}}
    }).await?;
    Ok(())
}
