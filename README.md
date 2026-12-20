# Sphere Audio Visualizer

The Sphere Audio Visualizer is a cross-platform audio visualizer based on GPU-accelerated visualizations. The shaders are implemented in [WESL](https://wesl-lang.dev/) and compiled to [WGSL](https://gpuweb.github.io/gpuweb/wgsl/) when the application starts. Thanks to [WGPU](https://wgpu.rs/) the software is compatible with Vulkan, D3D12, D3D11, Metal, WebGPU, WebGL and OpenGLES. Thanks to [FFmpeg](https://ffmpeg.org/) the software can play a variety of audio files and export the results to a variety of encodings.

## Table of content

- [Build from source](#build-from-source)
- [Author](#author)
- [License](#license)
- [Acknowledgments](#acknowledgments)

## Build from source

### Prerequisites

Please go to the following website and follow the 
instructions. It will be quick and painless (hopefully).

- <https://rustup.rs/>

FFmpeg does not need to be installed. The build fetches a static `ffmpeg` executable from the
builds listed on <https://ffmpeg.org/download.html> ([BtbN](https://github.com/BtbN/FFmpeg-Builds)
for Linux and Windows, [evermeet.cx](https://evermeet.cx/ffmpeg/) for macOS) into `target/ffmpeg`.
`curl` has to be available. On Linux the ALSA development files are needed as well
(e.g. `libasound2-dev` on Debian/Ubuntu, `alsa-lib` on Arch).

### Build

If you have installed rustup and successfully cloned the 
repository, you can go ahead and open a terminal in the project
folder and run: 

```
cargo xtask run --bin sphere-audio-visualizer-desktop --release
```

`cargo xtask <cargo command>` fetches FFmpeg on first use and then runs the cargo command
with the project-local FFmpeg, e.g. `cargo xtask build` or `cargo xtask test`. The FFmpeg
version is pinned in [xtask/src/main.rs](xtask/src/main.rs).

To create a self-contained directory with the executable and the `ffmpeg` executable it runs, run:

```
cargo xtask package --name my_package
```

The result is placed in `dist/my_package`. Note that the bundled `ffmpeg` is a GPLv3 build
(it contains x264 and x265), its license text is copied to `dist/my_package/licenses/ffmpeg`.

The shaders and the color management config (`config.ocio`) are loaded from [assets](assets) at runtime, either from the working
directory or from the directory of the executable.

A video can also be exported without opening a window, see
`sphere-audio-visualizer-desktop export --help`.

### End to end test

`cargo xtask test` includes an end to end test ([sphere-audio-visualizer-desktop/tests/e2e.rs](sphere-audio-visualizer-desktop/tests/e2e.rs))
that exports a video of a generated test tone and compares some of its frames with the reference
images in `sphere-audio-visualizer-desktop/tests/e2e/`. The rendered frames, and a diff image for
every mismatch, end up in `target/e2e/`. After an intended visual change, update the references with:

```
E2E_BLESS=1 cargo xtask test --release --package sphere-audio-visualizer-desktop --test e2e
```

`WGPU_BACKEND` selects the graphics backend, e.g. `WGPU_BACKEND=vulkan` together with Mesa's
software driver lavapipe, as the CI does.

If you have a problem running the appropriate Command on the operating system 
of your choice fears not opening an issue. 
I do not have all the operating systems at my disposal to test
all the backends.

## Author

* **Philipp Haustein** - [MrInformatic](https://github.com/MrInformatic)

## License

This project is licensed under the MIT License - see the [LICENSE.md](LICENSE.md) file for details

## Acknowledgments

- WGPU <https://wgpu.rs/>
- WInit <https://github.com/rust-windowing/winit>
- WGSL <https://gpuweb.github.io/gpuweb/wgsl/>
- WESL <https://github.com/webgpu-tools/wesl-rs>
- EGUI <https://github.com/emilk/egui>
- Rapier <https://www.rapier.rs/>
- Rayon <https://github.com/rayon-rs/rayon>
- FFmpeg <https://ffmpeg.org/>
- cpal <https://github.com/RustAudio/cpal>
- ocio-rs <https://github.com/doubleailes/ocio-rs>
- Filmic Blender by Troy Sobotka <https://github.com/sobotka/filmic-blender>
