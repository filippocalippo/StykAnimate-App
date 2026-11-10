//! Home's Start: the startup animation on a canvas of another shape (`createStartupDocument({canvas})` in
//! `src/startup-document.mjs`). Blue stays where it stands relative to the canvas, its hand and foot controls with it.

use std::sync::Arc;
use styk_doc::Value;

/// The three shapes Start offers, in its order, with their catalogue names (`STARTUP_CANVASES`).
pub const CANVASES: [(&str, &str, u32, u32); 3] = [("landscape", "home.start.landscape", 960, 540), ("portrait", "home.start.portrait", 540, 960), ("square", "home.start.square", 720, 720)];

/// `startup` (the landscape startup document) on a `width` × `height` canvas. Every figure's root moves to the same
/// place relative to the canvas (rounded, as today), and every hand and foot control's target moves with it.
pub fn on_canvas(startup: &Value, width: u32, height: u32) -> Value {
    let (Some(old_w), Some(old_h)) = (startup.get("canvas_width").and_then(Value::as_f64), startup.get("canvas_height").and_then(Value::as_f64)) else { return startup.clone() };
    if old_w == f64::from(width) && old_h == f64::from(height) {
        return startup.clone();
    }
    let place = |x: f64, y: f64| ((x / old_w * f64::from(width)).round(), (y / old_h * f64::from(height)).round());
    let mut document = walk(startup, &place);
    if let Value::Obj(root) = &mut document {
        let root = Arc::make_mut(root);
        root.set("canvas_width", Value::Num(f64::from(width)));
        root.set("canvas_height", Value::Num(f64::from(height)));
    }
    document
}

fn walk(value: &Value, place: &dyn Fn(f64, f64) -> (f64, f64)) -> Value {
    match value {
        Value::Obj(obj) => {
            let mut out = (**obj).clone();
            for (key, child) in obj.iter() {
                out.set(key, walk(child, place));
            }
            if let (Some(x), Some(y)) = (obj.get("root_x").and_then(Value::as_f64), obj.get("root_y").and_then(Value::as_f64)) {
                let (nx, ny) = place(x, y);
                out.set("root_x", Value::Num(nx));
                out.set("root_y", Value::Num(ny));
                if let Some(Value::Obj(controls)) = obj.get("_stykIK") {
                    let mut moved = (**controls).clone();
                    for (name, control) in controls.iter() {
                        let Value::Obj(control) = control else { continue };
                        let Some(Value::Obj(target)) = control.get("target") else { continue };
                        let mut target = (**target).clone();
                        if let (Some(tx), Some(ty)) = (target.get("x").and_then(Value::as_f64), target.get("y").and_then(Value::as_f64)) {
                            target.set("x", Value::Num(tx + nx - x));
                            target.set("y", Value::Num(ty + ny - y));
                        }
                        let mut control = (**control).clone();
                        control.set("target", Value::object(target));
                        moved.set(name, Value::object(control));
                    }
                    out.set("_stykIK", Value::object(moved));
                }
            }
            Value::object(out)
        }
        Value::Arr(items) => Value::array(items.iter().map(|item| walk(item, place)).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_doc::json;

    #[test]
    fn blue_keeps_his_place_on_a_vertical_canvas_and_his_controls_follow() {
        let startup = json::parse(br#"{"canvas_width":960,"canvas_height":540,"keyframes":[{"objects":[{"root_x":480,"root_y":280,"_stykIK":{"hand":{"target":{"x":500,"y":300}}}}]}]}"#).unwrap();
        let vertical = on_canvas(&startup, 540, 960);
        assert_eq!(vertical.get("canvas_width").and_then(Value::as_f64), Some(540.0));
        let object = vertical.path(&["keyframes"]).and_then(|k| k.item(0)).and_then(|f| f.get("objects").and_then(|o| o.item(0))).unwrap();
        assert_eq!(object.get("root_x").and_then(Value::as_f64), Some(270.0));
        assert_eq!(object.get("root_y").and_then(Value::as_f64), Some(498.0));
        let target = object.path(&["_stykIK", "hand", "target"]).unwrap();
        assert_eq!(target.get("x").and_then(Value::as_f64), Some(290.0));
        assert_eq!(target.get("y").and_then(Value::as_f64), Some(518.0));
        assert_eq!(on_canvas(&startup, 960, 540), startup, "landscape is the startup document itself");
    }
}
