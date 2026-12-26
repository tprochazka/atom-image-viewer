# egui-directx11 fork

Based on [egui-directx11 0.13.0+egui-0.35.0](https://crates.io/crates/egui-directx11/0.13.0+egui-0.35.0) at [38201f9b9620a26c3e3740775fcaf24487f1dde1](https://github.com/NekomaruQwQ/egui-directx11/commit/38201f9b9620a26c3e3740775fcaf24487f1dde1). The upstream crate archive SHA-256 is `e6a92d7edaf05aefc0ed9a0ecba4765035fa5eb14061ea242e406c624e5289aa`.

ATom Image Viewer builds the renderer against egui 0.37. The local changes apply grouped texture updates in order and hold textures until the frame that references them has been drawn. The sampler clamps to the texture edge like egui's default sampler. This keeps linear filtering from mixing opaque white into the small discs at the top of egui's font atlas. The original HLSL sources and compiled shaders are included.
