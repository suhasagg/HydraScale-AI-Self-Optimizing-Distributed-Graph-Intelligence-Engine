use hydrascale::kernel::{Snapshot,LearnedPlanner};
fn main(){
    let graph=Snapshot::new(42,(0..10000u64).flat_map(|x|(1..=8).map(move|d|(x,(x+d)%10000))));
    let mut planner=LearnedPlanner::default();
    for src in 0..20{planner.train(&graph,src,3,500,4).expect("equivalence");}
    let(plan,ids)=planner.execute(&graph,42,3,500,4).expect("query");
    println!("epoch={} plan={:?} distinct_reachable={}",graph.epoch,plan,ids.len());
}
