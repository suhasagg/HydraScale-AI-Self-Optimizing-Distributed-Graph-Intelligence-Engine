//! Reference immutable adjacency kernel; not linked into HydraDB.
//! Reachability uses bounded walks, not simple paths or shortest paths.
use std::{collections::{BTreeSet,HashMap},time::Instant};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum Plan{Serial,Parallel}
#[derive(Clone,Debug)]
pub struct Snapshot{pub epoch:u64,adj:HashMap<u64,Vec<u64>>}
impl Snapshot{
    pub fn new(epoch:u64,edges:impl IntoIterator<Item=(u64,u64)>)->Self{
        let mut adj:HashMap<u64,Vec<u64>>=HashMap::new();
        for(a,b)in edges{adj.entry(a).or_default().push(b);}
        for v in adj.values_mut(){v.sort_unstable();v.dedup();}
        Self{epoch,adj}
    }
    fn expand(&self,front:&[u64])->BTreeSet<u64>{
        front.iter().filter_map(|n|self.adj.get(n)).flatten().copied().collect()
    }
    pub fn reachable(&self,source:u64,hops:u8,limit:usize,plan:Plan,workers:usize)->Result<Vec<u64>,&'static str>{
        if !(1..=8).contains(&hops)||limit==0||limit>100_000||!(1..=32).contains(&workers){return Err("invalid traversal bounds");}
        let mut frontier=vec![source];let mut reached=BTreeSet::new();
        for _ in 0..hops{
            if frontier.is_empty(){break;}
            let next=if plan==Plan::Parallel&&frontier.len()>1{
                let size=frontier.len().div_ceil(workers);
                std::thread::scope(|scope|{
                    let jobs:Vec<_>=frontier.chunks(size).map(|chunk|scope.spawn(move||self.expand(chunk))).collect();
                    let mut merged=BTreeSet::new();
                    for job in jobs{merged.extend(job.join().expect("worker panic"));}
                    merged
                })
            }else{self.expand(&frontier)};
            if next.len()>1_000_000{return Err("frontier budget exceeded");}
            reached.extend(next.iter().copied());
            if reached.len()>1_000_000{return Err("result budget exceeded");}
            frontier=next.into_iter().collect();
        }
        Ok(reached.into_iter().take(limit).collect())
    }
}
#[derive(Default)]
pub struct LearnedPlanner{cost:HashMap<(u8,u8,Plan),(f64,u32)>}
impl LearnedPlanner{
    fn bucket(degree:usize)->u8{(usize::BITS-degree.max(1).leading_zeros()).min(32) as u8}
    pub fn choose(&self,degree:usize,hops:u8)->Plan{
        let b=Self::bucket(degree);
        let a=self.cost.get(&(b,hops,Plan::Serial));
        let p=self.cost.get(&(b,hops,Plan::Parallel));
        match(a,p){(Some((a,na)),Some((p,np)))if *na>=3&&*np>=3&&*p<0.9* *a=>Plan::Parallel,_=>Plan::Serial}
    }
    pub fn train(&mut self,s:&Snapshot,src:u64,hops:u8,limit:usize,workers:usize)->Result<(),&'static str>{
        let b=Self::bucket(s.adj.get(&src).map_or(0,Vec::len));
        let t=Instant::now();let a=s.reachable(src,hops,limit,Plan::Serial,workers)?;let a_ms=t.elapsed().as_secs_f64();
        let t=Instant::now();let p=s.reachable(src,hops,limit,Plan::Parallel,workers)?;let p_ms=t.elapsed().as_secs_f64();
        if a!=p{return Err("planner equivalence failed");}
        for(plan,ms)in[(Plan::Serial,a_ms),(Plan::Parallel,p_ms)]{
            let e=self.cost.entry((b,hops,plan)).or_insert((ms,0));e.0=0.8*e.0+0.2*ms;e.1=e.1.saturating_add(1);
        }
        Ok(())
    }
    pub fn execute(&self,s:&Snapshot,src:u64,hops:u8,limit:usize,workers:usize)->Result<(Plan,Vec<u64>),&'static str>{
        let plan=self.choose(s.adj.get(&src).map_or(0,Vec::len),hops);
        Ok((plan,s.reachable(src,hops,limit,plan,workers)?))
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn cycles_and_parallel_equivalence(){
        let s=Snapshot::new(9,[(1,2),(1,3),(2,1),(3,4),(4,1)]);
        let a=s.reachable(1,3,100,Plan::Serial,2).unwrap();
        assert_eq!(a,vec![1,2,3,4]);
        assert_eq!(a,s.reachable(1,3,100,Plan::Parallel,2).unwrap());
        let mut p=LearnedPlanner::default();for _ in 0..3{p.train(&s,1,3,100,2).unwrap();}
        assert_eq!(p.execute(&s,1,3,100,2).unwrap().1,a);
    }
    #[test]fn invalid_bounds(){assert!(Snapshot::new(1,[]).reachable(1,0,1,Plan::Serial,1).is_err());}
}
