use dyn_structural::{register, structural};
use serde::{Deserialize, Serialize};

#[structural]
pub trait Thing {
    fn run(&self);
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct A {
    x: u32,
}

#[register]
impl Thing for A {
    fn run(&self) {
        println!("A x={}", self.x);
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct B {
    name: String,
    y: bool,
}

#[register]
impl Thing for B {
    fn run(&self) {
        println!("B {} {}", self.name, self.y);
    }
}

#[derive(Serialize, Deserialize)]
struct Config {
    things: Vec<Box<dyn Thing>>,
}

fn main() -> Result<(), serde_json::Error> {
    let cfg: Config =
        serde_json::from_str(r#"{ "things": [ {"x": 1}, {"name": "hi", "y": true} ] }"#)?;
    for t in &cfg.things {
        t.run();
    }
    println!("{}", serde_json::to_string(&cfg)?);

    let bad = serde_json::from_str::<Config>(r#"{ "things": [ {"x": 1, "y": true} ] }"#);
    println!("{}", bad.err().unwrap());
    Ok(())
}
