{
  description = "AkironMux v3 — cross-host multi-agent workspace for Codex, Antigravity, and Pi Agent";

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
        "aarch64-darwin"
      ];

      flake =
        let
          mkAkmuxdOptions =
            {
              lib,
              pkgs,
              serviceDescription,
            }:
            {
              enable = lib.mkEnableOption serviceDescription;
              package = lib.mkOption {
                type = lib.types.package;
                default = self.packages.${pkgs.stdenv.hostPlatform.system}.akmuxd;
                description = "The akmuxd package to run.";
              };
              noTray = lib.mkOption {
                type = lib.types.bool;
                default = true;
                description = "Pass `--no-tray` to `akmuxd serve` to disable the daemon-hosted system tray (recommended for systemd services, WSL, SSH, and headless hosts).";
              };
              socket = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
                example = "/run/user/1000/akmux/akmuxd.sock";
                description = "Optional custom Unix domain socket path passed via `--socket`.";
              };
              listenE2ee = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
                example = "0.0.0.0:48291";
                description = "Optional TCP bind address for Direct E2EE WebSocket listener.";
              };
              advertiseEndpoints = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                example = [ "ws://100.64.0.10:48291" ];
                description = "Advertised Direct E2EE endpoints embedded in Pairing Offers.";
              };
              relayUrl = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
                example = "wss://relay.example.com";
                description = "Optional zero-knowledge akmux-relay WebSocket URL.";
              };
              pushBridgeUrl = lib.mkOption {
                type = lib.types.nullOr lib.types.str;
                default = null;
                example = "http://127.0.0.1:48292/push";
                description = "Optional stateless zero-plaintext HTTP Push Bridge endpoint.";
              };
              extraArgs = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                example = [ ];
                description = "Extra command-line arguments appended to `akmuxd serve`.";
              };
              environment = lib.mkOption {
                type = lib.types.attrsOf lib.types.str;
                default = { };
                example = {
                  AKMUX_HOST_VAULT = "1";
                };
                description = "Additional environment variables passed to the akmuxd systemd user service.";
              };
            };

          mkAkmuxdArgs =
            lib: cfg:
            [ "serve" ]
            ++ lib.optionals cfg.noTray [ "--no-tray" ]
            ++ lib.optionals (cfg.socket != null) [
              "--socket"
              cfg.socket
            ]
            ++ lib.optionals (cfg.listenE2ee != null) [
              "--listen-e2ee"
              cfg.listenE2ee
            ]
            ++ lib.optionals (cfg.relayUrl != null) [
              "--relay-url"
              cfg.relayUrl
            ]
            ++ lib.optionals (cfg.pushBridgeUrl != null) [
              "--push-bridge-url"
              cfg.pushBridgeUrl
            ]
            ++ lib.concatMap (ep: [
              "--advertise-endpoint"
              ep
            ]) cfg.advertiseEndpoints
            ++ cfg.extraArgs;
        in
        {
          nixosModules.akmuxd =
            {
              config,
              lib,
              pkgs,
              ...
            }:
            let
              cfg = config.services.akmuxd;
              args = mkAkmuxdArgs lib cfg;
            in
            {
              options.services.akmuxd = mkAkmuxdOptions {
                inherit lib pkgs;
                serviceDescription = "AkironMux v3 persistent Host Daemon (akmuxd) user service";
              };

              config = lib.mkIf cfg.enable {
                systemd.user.services.akmuxd = {
                  description = "AkironMux v3 Host Daemon (akmuxd)";
                  wantedBy = [ "default.target" ];
                  after = [ "network-online.target" ];
                  environment = cfg.environment;
                  serviceConfig = {
                    Type = "simple";
                    ExecStart = "${cfg.package}/bin/akmuxd ${lib.escapeShellArgs args}";
                    Restart = "on-failure";
                    RestartSec = "3s";
                  };
                };
              };
            };

          homeManagerModules.akmuxd =
            {
              config,
              lib,
              pkgs,
              ...
            }:
            let
              cfg = config.services.akmuxd;
              args = mkAkmuxdArgs lib cfg;
            in
            {
              options.services.akmuxd = mkAkmuxdOptions {
                inherit lib pkgs;
                serviceDescription = "AkironMux v3 persistent Host Daemon (akmuxd) Home Manager user service";
              };

              config = lib.mkIf cfg.enable {
                systemd.user.services.akmuxd = {
                  Unit = {
                    Description = "AkironMux v3 Host Daemon (akmuxd)";
                    After = [ "network-online.target" ];
                  };
                  Service =
                    {
                      Type = "simple";
                      ExecStart = "${cfg.package}/bin/akmuxd ${lib.escapeShellArgs args}";
                      Restart = "on-failure";
                      RestartSec = 3;
                    }
                    // lib.optionalAttrs (cfg.environment != { }) {
                      Environment = lib.mapAttrsToList (
                        k: v: ''"${k}=${lib.replaceStrings [ "\\" "\"" ] [ "\\\\" "\\\"" ] v}"''
                      ) cfg.environment;
                    };
                  Install = {
                    WantedBy = [ "default.target" ];
                  };
                };
              };
            };
        };

      perSystem =
        { system, ... }:
        let
          overlays = [ (import rust-overlay) ];
          pkgs = import nixpkgs { inherit system overlays; };
          # gpui-kit 0.12 currently requires nightly Rust (keep synced with rust-toolchain.toml).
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
          version = cargoToml.workspace.package.version;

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

          # Portable shared-library closure for standalone downloaded Chromium / CEF runtimes
          # on NixOS (patched automatically via patchelf; zero dependency on steam-run or system browsers).
          linuxChromiumRuntimeLibs = with pkgs; [
            alsa-lib
            at-spi2-atk
            atk
            cairo
            cups
            dbus
            expat
            fontconfig
            freetype
            glib
            gtk3
            libGL
            libdrm
            libgbm
            libx11
            libxcb
            libxcomposite
            libxdamage
            libxext
            libxfixes
            libxkbcommon
            libxrandr
            libxshmfence
            mesa
            nspr
            nss
            pango
            stdenv.cc.cc.lib
            systemd
            vulkan-loader
            wayland
          ];

          linuxChromiumRpath = pkgs.lib.makeLibraryPath linuxChromiumRuntimeLibs;
          linuxElfInterpreter = pkgs.stdenv.cc.bintools.dynamicLinker;

          # Keep `pkgs.sqlite` even though Cargo.toml enables `rusqlite/bundled`:
          # nixpkgs' `cargoUseSystemLibs` hook exports `LIBSQLITE3_SYS_USE_PKG_CONFIG=1`,
          # overriding `bundled` and forcing `libsqlite3-sys` to link `-lsqlite3` via pkg-config.
          sqliteBuildInputs = [ pkgs.sqlite ];

          buildInputs =
            sqliteBuildInputs ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux linuxBuildInputs;

          linuxHybridEglHook = ''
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
            nativeBuildInputs = [
              pkgs.pkg-config
            ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
              pkgs.makeWrapper
            ];
            nativeCheckInputs = [ pkgs.git ];
            inherit buildInputs;
            cargoBuildFlags = [
              "-p"
              "akmux-desktop"
              "-p"
              "akmux-daemon"
              "-p"
              "akmux-cef-host"
              "-p"
              "akmux-relay"
            ];
            cargoTestFlags = [
              "-p"
              "akmux-protocol"
              "-p"
              "akmux-config"
              "-p"
              "akmux-daemon"
              "-p"
              "akmux-cef-host"
              "-p"
              "akmux-relay"
            ];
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
                --prefix PATH : "${pkgs.lib.makeBinPath [ pkgs.fontconfig pkgs.patchelf ]}" \
                --set-default AKMUX_ELF_INTERPRETER "${linuxElfInterpreter}" \
                --set-default AKMUX_CHROMIUM_RPATH "${linuxChromiumRpath}" \
                --run ${pkgs.lib.escapeShellArg linuxHybridEglHook}
              wrapProgram $out/bin/akmuxd \
                --prefix PATH : "${pkgs.lib.makeBinPath [ pkgs.patchelf ]}" \
                --set-default AKMUX_ELF_INTERPRETER "${linuxElfInterpreter}" \
                --set-default AKMUX_CHROMIUM_RPATH "${linuxChromiumRpath}"
              wrapProgram $out/bin/akmux-cef-host \
                --set-default AKMUX_CHROMIUM_RPATH "${linuxChromiumRpath}"
            '';
            meta = {
              description = "Cross-host multi-agent workspace for Codex, Antigravity, and Pi Agent";
              license = pkgs.lib.licenses.gpl3Only;
              mainProgram = "akmux";
              platforms = pkgs.lib.platforms.linux ++ pkgs.lib.platforms.darwin;
            };
          };

          akmuxd = rustPlatform.buildRustPackage {
            pname = "akmuxd";
            inherit version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = [
              pkgs.pkg-config
            ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
              pkgs.makeWrapper
            ];
            nativeCheckInputs = [ pkgs.git ];
            buildInputs = sqliteBuildInputs;
            cargoBuildFlags = [
              "-p"
              "akmux-daemon"
              "-p"
              "akmux-cef-host"
            ];
            cargoTestFlags = [
              "-p"
              "akmux-daemon"
              "-p"
              "akmux-cef-host"
            ];
            postFixup = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              wrapProgram $out/bin/akmuxd \
                --prefix PATH : "${pkgs.lib.makeBinPath [ pkgs.patchelf ]}" \
                --set-default AKMUX_ELF_INTERPRETER "${linuxElfInterpreter}" \
                --set-default AKMUX_CHROMIUM_RPATH "${linuxChromiumRpath}"
              wrapProgram $out/bin/akmux-cef-host \
                --set-default AKMUX_CHROMIUM_RPATH "${linuxChromiumRpath}"
            '';
            meta = {
              description = "AkironMux v3 headless Host Daemon (akmuxd)";
              license = pkgs.lib.licenses.gpl3Only;
              mainProgram = "akmuxd";
              platforms = pkgs.lib.platforms.linux ++ pkgs.lib.platforms.darwin;
            };
          };

          akmux-cef-host = rustPlatform.buildRustPackage {
            pname = "akmux-cef-host";
            inherit version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.makeWrapper ];
            cargoBuildFlags = [ "-p" "akmux-cef-host" ];
            cargoTestFlags = [ "-p" "akmux-cef-host" ];
            postFixup = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              wrapProgram $out/bin/akmux-cef-host \
                --set-default AKMUX_CHROMIUM_RPATH "${linuxChromiumRpath}"
            '';
            meta = {
              description = "AkironMux v3 standalone CEF browser host (akmux-cef-host)";
              license = pkgs.lib.licenses.gpl3Only;
              mainProgram = "akmux-cef-host";
              platforms = pkgs.lib.platforms.linux ++ pkgs.lib.platforms.darwin;
            };
          };

          akmux-relay = rustPlatform.buildRustPackage {
            pname = "akmux-relay";
            inherit version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [
              "-p"
              "akmux-relay"
            ];
            cargoTestFlags = [
              "-p"
              "akmux-relay"
            ];
            meta = {
              description = "AkironMux v3 zero-knowledge stateless E2EE blind relay";
              license = pkgs.lib.licenses.gpl3Only;
              mainProgram = "akmux-relay";
              platforms = pkgs.lib.platforms.linux ++ pkgs.lib.platforms.darwin;
            };
          };
        in
        {
          packages = {
            default = akmux;
            inherit akmux akmuxd akmux-cef-host akmux-relay;
          };

          apps = {
            default = {
              type = "app";
              program = "${akmux}/bin/akmux";
              meta.description = akmux.meta.description;
            };
            akmux = {
              type = "app";
              program = "${akmux}/bin/akmux";
              meta.description = akmux.meta.description;
            };
            akmuxd = {
              type = "app";
              program = "${akmuxd}/bin/akmuxd";
              meta.description = akmuxd.meta.description;
            };
            akmux-cef-host = {
              type = "app";
              program = "${akmux-cef-host}/bin/akmux-cef-host";
              meta.description = akmux-cef-host.meta.description;
            };
            akmux-relay = {
              type = "app";
              program = "${akmux-relay}/bin/akmux-relay";
              meta.description = akmux-relay.meta.description;
            };
          };

          devShells.default = pkgs.mkShell {
            name = "akiron-mux-dev";
            buildInputs = [
              rust
              pkgs.rust-analyzer
              pkgs.pkg-config
              pkgs.nodejs_22
              pkgs.pnpm
            ]
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.patchelf ]
            ++ buildInputs;
            shellHook = ''
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath buildInputs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
                export AKMUX_ELF_INTERPRETER="${linuxElfInterpreter}"
                export AKMUX_CHROMIUM_RPATH="${linuxChromiumRpath}"
              ''}
              ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux linuxHybridEglHook}
              # 常用开发与 WSL 独立守护进程测试命令：
              #   # 1. 在 WSL / 无头主机中单独启动 akmuxd 守护进程（关闭桌面托盘）
              #   cargo run -p akmux-daemon -- serve --no-tray
              #   # 2. 在 WSL / 远程主机中开启 Direct E2EE 监听，供 Windows 桌面端或移动端联调
              #   cargo run -p akmux-daemon -- serve --no-tray --listen-e2ee 0.0.0.0:48291
              #   # 3. 检查守护进程运行状态与 IPC Socket 路径
              #   cargo run -p akmux-daemon -- status
              #   # 4. 运行 akmuxd 守护进程单元与集成测试
              #   cargo test -p akmux-daemon
              echo "AkironMux v3 dev shell"
              echo "  cargo test --workspace --no-default-features                  — headless workspace tests"
              echo "  cargo test -p akmux-desktop --features gui                    — desktop GUI tests"
              echo "  cargo run -p akmux-daemon -- serve --no-tray                  — run standalone akmuxd (WSL / headless)"
              echo "  cargo run -p akmux-daemon -- serve --no-tray --listen-e2ee 0.0.0.0:48291  — akmuxd with Direct E2EE"
              echo "  cargo run -p akmux-desktop --features gui                     — launch GPUI desktop"
              echo "  nix build .#akmux / .#akmuxd / .#akmux-relay                  — build packages"
            '';
          };
        };
    };
}
