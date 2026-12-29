# Third-party notices

Zack includes these files:

| What | Where | License |
| --- | --- | --- |
| Inter | `crates/zack-app/assets/fonts/Inter-*.ttf` | [SIL Open Font License 1.1](../crates/zack-app/assets/fonts/Inter-LICENSE.txt) |
| Geist Mono | `crates/zack-app/assets/fonts/GeistMono.ttf` | [SIL Open Font License 1.1](../crates/zack-app/assets/fonts/OFL-GeistMono.txt) |
| Logos of agents in the README, from [lobe-icons](https://github.com/lobehub/lobe-icons) | `scripts/media/marks`, `docs/media/agents-*.svg` | [MIT](https://github.com/lobehub/lobe-icons/blob/master/LICENSE), Copyright (c) 2023 LobeHub |

The logos and icons inside the app, and code that Zack took from others, are listed in [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md). The logos and names belong to the companies behind the agents. Zack uses them only to say which agent is meant. None of these companies is behind Zack.

## Programs that Zack fetches or starts

They are not part of Zack. Each one has a fixed version, and Zack checks what it downloads.

| What | When | License |
| --- | --- | --- |
| [Pi](https://github.com/earendil-works/pi) | You open `zack agent` for the first time | MIT |
| [cua-driver](https://github.com/trycua/cua) | You let agents use a screen | MIT |
| [Cohere Transcribe 2.0 nano](https://huggingface.co/handy-computer) | You use the microphone for the first time | Apache-2.0 |
| [NVIDIA Nemotron 3 Diarization](https://huggingface.co/handy-computer) | You add the recording of a meeting | OpenMDW-1.1 |
| [LeStack](https://github.com/duozokker/lestack), a set of skills | You say yes to it | It has no license file yet. The skills in its `vendor` folder come from the repositories in its `upstream.json` |
| [Sonde](https://github.com/duozokker/sonde) | `up.sh` turns on web access | MIT |
| [SearXNG](https://github.com/searxng/searxng) | The same. It runs unchanged in a container of its own | AGPL-3.0 |

The server image contains the search model hs-embed-1 (MIT). Its origin is in [`licenses/hs-embed-1`](../licenses/hs-embed-1).

## Libraries

The Rust libraries are listed in `Cargo.lock`. Every release has their full license texts and the notices above in `THIRD_PARTY_LICENSES.txt`.
