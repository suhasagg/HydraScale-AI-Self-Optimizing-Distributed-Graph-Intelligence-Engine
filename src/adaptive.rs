//! Bounded online shadow policy trials with opt-in promotion and rollback.
use std::{collections::{HashMap,VecDeque},hash::Hash,time::{Duration,Instant}};
const CANDIDATES:[u32;4]=[1,2,3,5];
struct Shadow<K>{entries:HashMap<K,Instant>,fifo:VecDeque<K>,hits:u64}
impl<K:Copy+Eq+Hash> Shadow<K>{
    fn new()->Self{Self{entries:HashMap::new(),fifo:VecDeque::new(),hits:0}}
    fn observe(&mut self,key:K,n:u32,min:u32,cap:usize,ttl:Duration,now:Instant){
        if self.entries.get(&key).is_some_and(|at|now.duration_since(*at)<ttl){self.hits+=1;return;}
        self.entries.remove(&key);self.fifo.retain(|v|*v!=key);
        if n>=min && cap>0{
            while self.entries.len()>=cap{if let Some(k)=self.fifo.pop_front(){self.entries.remove(&k);}else{break;}}
            self.entries.insert(key,now);self.fifo.push_back(key);
        }
    }
}
pub struct Adaptive<K>{
    candidates:[Shadow<K>;4],pub threshold:u32,pub promotions:u64,pub rollbacks:u64,
    requests:u64,failures:u64,attempts:u64,enabled:bool,cap:usize,ttl:Duration,
    pub last_hits:[u64;4],cooldown:u32,
}
impl<K:Copy+Eq+Hash> Adaptive<K>{
    pub fn new(enabled:bool,cap:usize,ttl:Duration)->Self{
        Self{candidates:std::array::from_fn(|_|Shadow::new()),threshold:2,promotions:0,rollbacks:0,
            requests:0,failures:0,attempts:0,enabled,cap,ttl,last_hits:[0;4],cooldown:0}
    }
    pub fn outcome(&mut self,ok:bool){self.attempts+=1;if !ok{self.failures+=1;}}
    pub fn observe(&mut self,key:K,n:u32){
        let now=Instant::now();
        for(i,s)in self.candidates.iter_mut().enumerate(){s.observe(key,n,CANDIDATES[i],self.cap,self.ttl,now);}
        self.requests+=1;if self.requests<256{return;}
        self.last_hits=std::array::from_fn(|i|self.candidates[i].hits);
        let base=CANDIDATES.iter().position(|x|*x==self.threshold).unwrap_or(1);
        let best=(0..4).max_by_key(|i|(self.last_hits[*i],std::cmp::Reverse(*i))).unwrap();
        let unhealthy=self.attempts>=20 && self.failures*20>self.attempts;
        if self.enabled{
            if unhealthy{
                if self.threshold!=2{self.threshold=2;self.rollbacks+=1;}
                self.cooldown=2;
            }else if self.cooldown>0{self.cooldown-=1;}
            else if self.last_hits[best]>=self.last_hits[base]+13{
                self.threshold=CANDIDATES[best];self.promotions+=1;self.cooldown=1;
            }
        }
        for s in &mut self.candidates{s.hits=0;}
        self.requests=0;self.attempts=0;self.failures=0;
    }
}
#[derive(Default)]
pub struct Predictor<K>{previous:Option<K>,edges:HashMap<K,HashMap<K,u32>>}
impl<K:Copy+Eq+Hash+Ord> Predictor<K>{
    pub fn new()->Self{Self{previous:None,edges:HashMap::new()}}
    pub fn observe(&mut self,key:K){
        if let Some(prev)=self.previous{
            if self.edges.len()>=4096 && !self.edges.contains_key(&prev){self.edges.clear();}
            let e=self.edges.entry(prev).or_default();
            if e.len()>=16 && !e.contains_key(&key){e.clear();}
            let n=e.entry(key).or_default();*n=n.saturating_add(1);
        }
        self.previous=Some(key);
    }
    pub fn predict(&self,key:K)->Vec<K>{
        let Some(e)=self.edges.get(&key)else{return vec![]};
        let total:u64=e.values().map(|n|u64::from(*n)).sum();
        let mut v:Vec<_>=e.iter().filter(|(k,n)|**k!=key&&**n>=3&&u64::from(**n)*4>=total).map(|(k,n)|(*k,*n)).collect();
        v.sort_by_key(|(k,n)|(std::cmp::Reverse(*n),*k));
        v.into_iter().take(2).map(|(k,_)|k).collect()
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn prediction(){
        let mut p=Predictor::new();for _ in 0..5{p.observe(1);p.observe(2);}
        assert_eq!(p.predict(1),vec![2]);
    }
    #[test]fn shadow_promotion_rollback(){
        for enabled in [false,true]{
            let mut a=Adaptive::new(enabled,512,Duration::from_secs(60));
            for i in 0..256{a.observe(i/2,1+i%2);}
            assert_eq!(a.threshold,if enabled{1}else{2});
            if enabled{for _ in 0..256{a.outcome(false);a.observe(9,3);}assert_eq!(a.threshold,2);assert_eq!(a.rollbacks,1);}
        }
    }
}
