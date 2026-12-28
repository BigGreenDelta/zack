use candle_core::{DType, Device, Tensor};
use candle_transformers::models::modernbert::{Config, ModernBert};
use spike::*;
fn main() {
    let s = std::time::Instant::now();
    let config: Config = serde_json::from_slice(&std::fs::read(dir().join("config.json")).unwrap()).unwrap();
    let file = dir().join("model.safetensors");
    let names = unsafe { candle_core::safetensors::MmapedSafetensors::new(&file) }.unwrap();
    let bare = names.tensors().iter().any(|(n, _)| n.starts_with("embeddings."));
    let vb = unsafe { candle_nn::VarBuilder::from_mmaped_safetensors(&[&file], DType::F32, &Device::Cpu) }.unwrap()
        .rename_f(move |n: &str| if bare { n.trim_start_matches("model.").to_owned() } else { n.to_owned() });
    let model = ModernBert::load(vb, &config).unwrap();
    note("model", s);
    let s = std::time::Instant::now();
    let t = tokenizer();
    note("tokenizer", s);
    bench("candle", |ids| {
        let n = ids.len();
        let ids = Tensor::new(ids, &Device::Cpu).unwrap().unsqueeze(0).unwrap();
        let mask = Tensor::ones((1, n), DType::U32, &Device::Cpu).unwrap();
        let out = model.forward(&ids, &mask).unwrap();
        pool(&out.flatten_all().unwrap().to_vec1::<f32>().unwrap())
    }, &t);
}
