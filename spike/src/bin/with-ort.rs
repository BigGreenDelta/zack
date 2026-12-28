use ort::{session::{Session, builder::GraphOptimizationLevel}, value::TensorRef};
use spike::*;
fn main() {
    let s = std::time::Instant::now();
    let env = ort::init_from(std::env::var("ORT_DYLIB_PATH").unwrap()).unwrap().with_telemetry(false).build().unwrap();
    let mut session = Session::builder(&env).unwrap()
        .with_optimization_level(GraphOptimizationLevel::Level3).unwrap()
        .with_intra_threads(threads()).unwrap()
        .with_memory_pattern(false).unwrap()
        .commit_from_file(dir().join("model.onnx")).unwrap();
    note("model", s);
    let s = std::time::Instant::now();
    let t = tokenizer();
    note("tokenizer", s);
    bench("ort", |ids| {
        let ids: Vec<i64> = ids.iter().map(|i| i64::from(*i)).collect();
        let mask = vec![1i64; ids.len()];
        let shape = [1usize, ids.len()];
        let out = session.run(ort::inputs![
            "input_ids" => TensorRef::from_array_view((shape, &ids[..])).unwrap(),
            "attention_mask" => TensorRef::from_array_view((shape, &mask[..])).unwrap()]).unwrap();
        pool(out[0].try_extract_tensor::<f32>().unwrap().1)
    }, &t);
}
