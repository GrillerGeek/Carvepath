//! 3D toolpaths that cut a model's underside, from side 2 of a double-sided job.

use carvepath_engine::job::{Kind, Models, ToolpathDef, rebuild, relief_side};
use carvepath_engine::ops::{Tool, ToolKind};
use carvepath_engine::relief::*;
use carvepath_engine::setup::{JobSetup, JobType, Setup, Side, gap_for_side};

/// A 10 x 10 block, flat on top at Z 4, its underside a pyramid down to an apex at (5, 5, 0):
/// a spoon bowl upside down. From above it is flat; from below the apex is its highest point.
fn bowl() -> (serde_json::Value, serde_json::Value) {
    let measure = serde_json::json!({ "bodies": [ { "name": "Bowl", "measured_by": "mesh", "kernel": { "faces": 6 },
        "bbox": { "min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 4.0] } } ] });
    let mesh = serde_json::json!({
        "positions": [[0, 0, 4], [10, 0, 4], [10, 10, 4], [0, 10, 4], [5, 5, 0]],
        "triangles": [[0, 1, 2], [0, 2, 3], [1, 0, 4], [2, 1, 4], [3, 2, 4], [0, 3, 4]]
    });
    (measure, mesh)
}

fn read(underside: bool) -> Heightmap {
    let (measure, mesh) = bowl();
    let src = ReliefSource { resolution: 0.25, underside, ..Default::default() };
    read_body(&src, "Bowl", 3.0, &serde_json::Value::Null, |cmd, _| Ok(if cmd == "inspect.measure" { measure.clone() } else { mesh.clone() }))
        .unwrap()
        .map
}

#[test]
fn the_top_is_read_from_above() {
    let hm = read(false);
    for (x, y) in [(5.0, 5.0), (1.0, 1.0), (9.0, 3.0)] {
        assert!(hm.sample(x, y).abs() < 1e-6, "flat top at ({x}, {y}): {}", hm.sample(x, y));
    }
}

#[test]
fn the_underside_is_read_from_below() {
    let hm = read(true);
    // Turned over, the apex is the top (Z0) and the pyramid falls 4 mm to its edges.
    assert!(hm.sample(5.0, 5.0).abs() < 1e-6, "apex: {}", hm.sample(5.0, 5.0));
    let edge = hm.sample(0.0, 5.0);
    assert!((edge + 4.0).abs() < 1e-6, "edge: {edge}");
    let half = hm.sample(2.5, 5.0);
    assert!((half + 2.0).abs() < 1e-6, "half way: {half}");
    // XY is not mirrored here: the export mirrors side 2 for the flip.
    assert!((hm.sample(5.0, 2.5) - hm.sample(2.5, 5.0)).abs() < 1e-6);
}

#[test]
fn the_underside_is_read_by_rays_from_below() {
    let big = serde_json::json!({ "bodies": [ { "name": "Bowl", "measured_by": "mesh", "kernel": { "faces": 200000 },
        "bbox": { "min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, 4.0] } } ] });
    let src = ReliefSource { resolution: 0.5, underside: true, ..Default::default() };
    let r = read_body(&src, "Bowl", 3.0, &serde_json::Value::Null, |cmd, p| {
        if cmd == "inspect.measure" {
            return Ok(big.clone());
        }
        let rays = p["rays"].as_array().unwrap();
        // Each ray starts below the model and points up; it meets the pyramid first.
        let hits: Vec<serde_json::Value> = rays
            .iter()
            .map(|r| {
                assert!(r["origin"][2].as_f64().unwrap() < 0.0 && r["dir"][2].as_f64().unwrap() > 0.0);
                let (x, y) = (r["origin"][0].as_f64().unwrap(), r["origin"][1].as_f64().unwrap());
                let z = 4.0 * (x - 5.0).abs().max((y - 5.0).abs()) / 5.0;
                serde_json::json!([{ "body": "Bowl", "point": [x, y, z] }])
            })
            .collect();
        Ok(serde_json::json!({ "hits": hits }))
    })
    .unwrap();
    assert_eq!(r.by, ReadBy::Rays);
    assert!(r.map.sample(5.0, 5.0).abs() < 1e-6);
    assert!((r.map.sample(0.0, 5.0) + 4.0).abs() < 1e-6);
    // Kept apart from a read of the top.
    let top = ReliefSource { underside: false, ..src.clone() };
    let g = src.grid([0.0; 3], [10.0, 10.0, 4.0], 3.0).unwrap();
    assert_ne!(cache_key("Bowl", [0.0; 3], [10.0, 10.0, 4.0], 1, &src, &g), cache_key("Bowl", [0.0; 3], [10.0, 10.0, 4.0], 1, &top, &g));
}

fn double_sided(thickness: f64) -> Setup {
    Setup { job: Some(JobSetup { job_type: JobType::DoubleSided, thickness, width: 50.0, height: 50.0, ..Default::default() }), ..Default::default() }
}

fn finishing(underside: bool) -> ToolpathDef {
    let p = FinishParams {
        tool: Tool { kind: ToolKind::BallNose, diameter: 3.175, stepover: 0.2, ..Tool::default() },
        source: ReliefSource { resolution: 0.25, underside, ..Default::default() },
        ..Default::default()
    };
    ToolpathDef { name: "Back".into(), sketch: "Bowl".into(), profiles: vec![], curves: vec![], drawn: None, form: None, kind: Kind::Finishing3d(p) }
}

#[test]
fn the_underside_needs_a_double_sided_job() {
    assert_eq!(relief_side(&finishing(false), &Setup::default()).unwrap(), Side::One);
    let e = relief_side(&finishing(true), &Setup::default()).unwrap_err();
    assert!(e.0.contains("double sided"), "{}", e.0);
    assert_eq!(relief_side(&finishing(true), &double_sided(19.0)).unwrap(), Side::Two);
}

#[test]
fn the_underside_is_placed_from_the_materials_underside() {
    // A 4 mm model in 19 mm material, its top flush with side 1 (gap above 0): 15 mm of material
    // is under it, so on side 2 its (turned over) top is 15 mm below the face being cut.
    let hm = read(true);
    let st = double_sided(19.0);
    assert!((gap_for_side(&hm, 0.0, &st, false) - 0.0).abs() < 1e-9);
    assert!((gap_for_side(&hm, 0.0, &st, true) - 15.0).abs() < 1e-9);
    // Centred: 7.5 mm above and below.
    let mut centred = st.clone();
    if let Some(j) = centred.job.as_mut() {
        j.model_position = Some(carvepath_engine::setup::ModelPosition::GapAbove);
        j.model_gap = Some(7.5);
    }
    assert!((gap_for_side(&hm, 0.0, &centred, true) - 7.5).abs() < 1e-9);
}

#[test]
fn an_underside_toolpath_rebuilds_for_side_2() {
    let (measure, mesh) = bowl();
    let st = double_sided(19.0);
    let run = |cmd: &str, _: serde_json::Value| Ok(if cmd == "inspect.measure" { measure.clone() } else { mesh.clone() });
    let (ops, side) = rebuild(&finishing(true), &serde_json::Value::Null, &st, &mut Models::default(), run).unwrap();
    assert_eq!(side, Side::Two);
    // The ball nose reaches the apex 15 mm down and never cuts below the model's edge (19 mm).
    let zs: Vec<f64> = ops.iter().flat_map(|o| o.passes.iter().flat_map(|p| p.moves.iter().map(|m| m.to[2]))).collect();
    let deepest = zs.iter().copied().fold(f64::MAX, f64::min);
    assert!(deepest >= -19.0 - 1e-6 && deepest < -15.0, "deepest {deepest}");
    let (ops1, side1) = rebuild(&finishing(false), &serde_json::Value::Null, &st, &mut Models::default(), run).unwrap();
    assert_eq!(side1, Side::One);
    assert!(!ops1.is_empty());
}
