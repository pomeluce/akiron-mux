{
  description = "AkironMux — desktop model-provider configuration manager for Antigravity, Codex and Claude Code";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-parts,
      rust-overlay,
      ...
    }@inputs:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];

      perSystem =
        { system, ... }:
        let
          overlays = [ (import rust-overlay) ];
          pkgs = import nixpkgs { inherit system overlays; };
          # gpui-kit 0.12 currently requires nightly Rust because its
          # inspector derive uses an unstable std API (keep synced with rust-toolchain.toml).
          rust = pkgs.rust-bin.nightly."2026-08-14".default.override {
            extensions = [
              "rustfmt"
              "clippy"
              "rust-src"
            ];
          };
          rustPlatform = pkgs.makeRustPlatform {
            cargo = rust;
            rustc = rust;
          };
          cargoToml = fromTOML (builtins.readFile ./Cargo.toml);
          version = cargoToml.package.version;

          linuxBuildInputs = with pkgs; [
            alsa-lib
            fontconfig
            freetype
            libGL
            libx11
            libxcb
            libxkbcommon
            vulkan-loader
            wayland
            wayland-protocols
          ];

          buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux linuxBuildInputs;

          linuxHybridEglHook = ''
            # On hybrid NVIDIA systems the proprietary EGL vendor can be
            # selected for Wayland even when it cannot create the surface.
            # Prefer the Mesa vendor when both NixOS GLVND vendors and a
            # non-NVIDIA DRM GPU are present, unless the user explicitly
            # configured EGL vendors or requested NVIDIA PRIME offload.
            if [ -z "''${__EGL_VENDOR_LIBRARY_FILENAMES:-}" ] &&
              [ -z "''${__NV_PRIME_RENDER_OFFLOAD:-}" ] &&
              [ -f /run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json ] &&
              [ -f /run/opengl-driver/share/glvnd/egl_vendor.d/10_nvidia.json ]; then
              _akmux_has_nvidia=0
              _akmux_has_other_gpu=0
              for _akmux_vendor_file in /sys/class/drm/card*/device/vendor; do
                [ -r "$_akmux_vendor_file" ] || continue
                _akmux_vendor=""
                read -r _akmux_vendor < "$_akmux_vendor_file" || [ -n "$_akmux_vendor" ] || continue
                case "$_akmux_vendor" in
                  0x10de|0x10DE) _akmux_has_nvidia=1 ;;
                  0x*) _akmux_has_other_gpu=1 ;;
                esac
              done
              if [ "$_akmux_has_nvidia" = 1 ] && [ "$_akmux_has_other_gpu" = 1 ]; then
                export __EGL_VENDOR_LIBRARY_FILENAMES=/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json
              fi
              unset _akmux_has_nvidia _akmux_has_other_gpu _akmux_vendor_file _akmux_vendor
            fi
          '';

          akmux = rustPlatform.buildRustPackage {
            pname = "akiron-mux";
            inherit version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
              pkgs.pkg-config
              pkgs.makeWrapper
            ];
            inherit buildInputs;
            # The GUI needs a display; the configuration engine is covered by
            # headless tests instead.
            cargoTestFlags = [ "--no-default-features" ];
            postInstall = ''
              install -Dm644 assets/akiron-mux.desktop \
                $out/share/applications/akiron-mux.desktop
              install -Dm644 assets/akiron-mux.svg \
                $out/share/icons/hicolor/scalable/apps/akiron-mux.svg
              install -Dm644 assets/icons/32x32.png \
                $out/share/icons/hicolor/32x32/apps/akiron-mux.png
              install -Dm644 assets/icons/128x128.png \
                $out/share/icons/hicolor/128x128/apps/akiron-mux.png
              install -Dm644 assets/icons/256x256.png \
                $out/share/icons/hicolor/256x256/apps/akiron-mux.png
              install -Dm644 assets/icons/512x512.png \
                $out/share/icons/hicolor/512x512/apps/akiron-mux.png
            '';
            postFixup = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              wrapProgram $out/bin/akmux \
                --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath linuxBuildInputs}" \
                --prefix PATH : "${pkgs.lib.makeBinPath [ pkgs.fontconfig ]}" \
                --run ${pkgs.lib.escapeShellArg linuxHybridEglHook}
            '';
            meta = {
              description = "Desktop model-provider configuration manager for Antigravity, Codex and Claude Code";
              license = pkgs.lib.licenses.gpl3Only;
              mainProgram = "akmux";
              platforms = pkgs.lib.platforms.linux ++ pkgs.lib.platforms.darwin;
            };
          };
        in
        {
          packages = {
            default = akmux;
            akmux = akmux;
          };

          apps.default = {
            type = "app";
            program = "${akmux}/bin/akmux";
          };

          devShells.default = pkgs.mkShell {
            name = "akiron-mux-dev";
            buildInputs = [
              rust
              pkgs.rust-analyzer
              pkgs.pkg-config
            ]
            ++ buildInputs;
            shellHook = ''
              # GPUI loads Wayland/GL libraries with dlopen at runtime, so the
              # dev shell must expose the Nix store libraries to the loader.
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath buildInputs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux linuxHybridEglHook}
              echo "AkironMux 2.0 dev shell"
              echo "  cargo test --no-default-features   — headless core tests"
              echo "  cargo run                          — launch the GPUI app"
              echo "  nix build .#                       — build the desktop app"
            '';
          };
        };
    };
}
