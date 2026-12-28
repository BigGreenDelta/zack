# hs-embed-1

The server image contains two files of this model in `/app/model`, unchanged: `model.onnx` and `tokenizer.json`. They are not in this repository. `scripts/search-model.sh` names their source and SHA-256.

| Part | From | Licence as published there |
|---|---|---|
| The model | [hindsight-ai/hs-embed-1](https://huggingface.co/hindsight-ai/hs-embed-1), revision `241c31fa81801ed1fedc5370a008b89d8ccba025`, Hindsight AI, 2026 | MIT |
| made from | [hotchpotch/bekko-embedding-v1-a25m](https://huggingface.co/hotchpotch/bekko-embedding-v1-a25m), Yuichi Tateno, 2026 | MIT |
| made from | [jhu-clsp/mmBERT-small](https://huggingface.co/jhu-clsp/mmBERT-small), Marc Marone, Orion Weller, William Fleshman, Eugene Yang, Dawn Lawrie and Benjamin Van Durme, 2025. Code: [JHU-CLSP/mmBERT](https://github.com/JHU-CLSP/mmBERT), Copyright (c) 2026 JHU-CLSP | MIT |
| The vocabulary in `tokenizer.json` | mmBERT names the Gemma 2 tokenizer of Google. Google publishes `tokenizer.model` in [google/gemma_pytorch](https://github.com/google/gemma_pytorch) | Apache-2.0 for that repository |

The model pages declare MIT for everything they contain. They have no licence file, no copyright line and no note of their own about the tokenizer. The authors above are the ones the pages name. The texts of both licences are in `MIT.txt` and `Apache-2.0.txt`.
