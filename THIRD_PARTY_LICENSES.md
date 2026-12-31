# Third-Party Licenses & Attribution

TinyHand is released under the [MIT License](LICENSE) and incorporates or builds upon the following open-source projects:

- **[dkaraush/tinyasr](https://github.com/dkaraush/tinyasr)** — Vendored pure-Rust INT4 ASR engine (`vendor/tinyasr/`), licensed under the **Apache License 2.0** (see [vendor/tinyasr/LICENSE](vendor/tinyasr/LICENSE)).
  - TinyASR models were trained primarily on [YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (CC BY 3.0) and distributed under Apache-2.0 at [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR).
- **[Silero VAD](https://github.com/snakers4/silero-vad)** — Voice Activity Detection model used by `tinyasr`, licensed under the **MIT License**.
- **[cjpais/Handy](https://github.com/cjpais/Handy)** — Design and UX inspiration for TinyHand's offline desktop dictation workflow, licensed under the **MIT License**.
- **Rust Crate Dependencies** — Standard open-source crates (`cpal`, `rtrb`, `eframe`/`egui`, `serde`, `toml`, `ureq`, `flate2`, `png`, `cc`) licensed under MIT / Apache-2.0 (see `Cargo.lock`).
