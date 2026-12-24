use std::io::Write;
use truco_solver::{first_trick::*, public::*};
fn main() {
    let a: Vec<u32> = std::env::args().skip(1).map(|x| x.parse().unwrap()).collect();
    let sh = Shared::new();
    let eq = std::sync::Arc::new(Equity::default());
    let set = Settings { refresh: 1e-3, branch: 3e-4, own_megabytes: 1500, ..Default::default() };
    let mut b = Solver::new(&sh, eq.clone(), [a[0] as u8, a[1] as u8], set, Memory::default());
    b.run(a[2]);
    println!("{:?}", b.gap());
    for rare in [1.0, 1e-3, 1e-4, 1e-5, 1e-6] {
        let e = b.export(rare);
        let raw: usize = e.iter().map(|x| x.3.len()).sum();
        let name = format!("/tmp/size_{rare}");
        let mut f = std::fs::File::create(&name).unwrap();
        e.iter().for_each(|x| f.write_all(&x.3).unwrap());
        std::process::Command::new("gzip").args(["-kf9", &name]).status().unwrap();
        println!(
            "rare {rare}: {} nodes, {raw} bytes, gz {}",
            e.len(),
            std::fs::metadata(name + ".gz").unwrap().len()
        );
    }
}
