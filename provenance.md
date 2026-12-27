# Asset credits

## Application icon

[Run Layers](assets/Multi-Launcher.svg) is original SVG artwork created with Codex for Multi-Launcher. The cyan play symbol and graphite layers use the [app palette](src/ui.rs). Resvg rendered the 1024 px master. ImageMagick produced the [Windows ICO](assets/Multi-Launcher.ico) and [macOS ICNS](assets/Multi-Launcher.icns). The original artwork is included under the [MIT license](LICENSE).

## Interface icons

The app uses Lucide 1.43.0 icons bundled with `gpui-kit-assets` 1.1.0. [LauncherAssets](src/assets.rs) adds project, file, Git and layout icons to the [default bundle](https://docs.rs/crate/gpui-kit-assets/1.1.0/source/default-icons.txt). The app sizes and colors the icons at render time.

The [ISC and MIT notices](docs/LICENSE-LUCIDE) credit Lucide Icons and Contributors and Cole Bemis for icons derived from Feather.
