use dyn_structural::{register, structural};
use serde::{Deserialize, Serialize};

#[structural]
trait Shape { fn name(&self) -> String; }

#[structural]
trait Other { fn id(&self) -> u32; }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Circle { r: f64 }
#[register]
impl Shape for Circle { fn name(&self) -> String { "circle".into() } }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Square { side: f64 }
#[register]
impl Shape for Square { fn name(&self) -> String { "square".into() } }

// Same shape as Circle, but registered for a different trait.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Widget { r: f64 }
#[register]
impl Other for Widget { fn id(&self) -> u32 { 7 } }

// Overlaps with Square for trait Shape.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Box2 { side: f64 }
#[register]
impl Shape for Box2 { fn name(&self) -> String { "box2".into() } }

#[test]
fn separate_registries() {
    let o: Box<dyn Other> = serde_json::from_str(r#"{"r": 1.0}"#).unwrap();
    assert_eq!(o.id(), 7);
    let s: Box<dyn Shape> = serde_json::from_str(r#"{"r": 1.0}"#).unwrap();
    assert_eq!(s.name(), "circle");
}

#[test]
fn ambiguity_is_an_error() {
    let e = serde_json::from_str::<Box<dyn Shape>>(r#"{"side": 2.0}"#).err().unwrap();
    assert!(e.to_string().contains("ambiguous, matched: Box2, Square"), "{e}");
}

#[test]
fn roundtrip() {
    let s: Box<dyn Shape> = serde_json::from_str(r#"{"r": 3.0}"#).unwrap();
    assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"r":3.0}"#);
}
