use rten::{Model, RunOptions, ThreadPool};
use rten_tensor::{NdTensor, prelude::*};
use spike::*;
use std::sync::Arc;
fn main() {
    let s = std::time::Instant::now();
    let model = Model::load_file(dir().join("model.onnx")).unwrap();
    note("model", s);
    let s = std::time::Instant::now();
    let t = tokenizer();
    note("tokenizer", s);
    let pool_ = Arc::new(ThreadPool::with_num_threads(threads()));
    let (a, b, o) = (model.node_id("input_ids").unwrap(), model.node_id("attention_mask").unwrap(), model.output_ids()[0]);
    bench("rten", |ids| {
        let n = ids.len();
        let ids = NdTensor::from_data([1, n], ids.iter().map(|i| *i as i32).collect::<Vec<_>>());
        let mask = NdTensor::<i32, 2>::full([1, n], 1);
        let mut options = RunOptions::default();
        options.thread_pool = Some(pool_.clone());
        let [out] = model.run_n([(a, ids.view().into()), (b, mask.view().into())].into(), [o], Some(options)).unwrap();
        let out: NdTensor<f32, 3> = out.try_into().unwrap();
        pool(&out.to_vec())
    }, &t);
}
