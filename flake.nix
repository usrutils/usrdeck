# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
{
  description = "Editor and daemon for stream controllers";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = make: nixpkgs.lib.genAttrs systems (system: make nixpkgs.legacyPackages.${system});

      # 13.1.0-rwx in Cargo.toml is the version 13.1-rwx, see docs/versions.md.
      cargo = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace.package.version;
      parts = builtins.match "([0-9]+)\\.([0-9]+)\\.0-(r|rw|rwx)" cargo;
      fix = builtins.elemAt parts 1;
      version = "${builtins.elemAt parts 0}${if fix == "0" then "" else ".${fix}"}-${builtins.elemAt parts 2}";

      # GPUI loads these while it runs.
      libraries =
        pkgs: with pkgs; [
          libGL
          libxkbcommon
          vulkan-loader
          wayland
        ];
    in
    {
      packages = forAllSystems (pkgs: rec {
        default = usrdeck;
        usrdeck = pkgs.rustPlatform.buildRustPackage {
          pname = "usrdeck";
          inherit version;
          src = self;
          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = with pkgs; [
            installShellFiles
            pkg-config
            python3
            wrapGAppsHook4
          ];
          buildInputs = with pkgs; [
            fontconfig
            freetype
            libxcb
            libxkbcommon
            udev
            webkitgtk_6_0
          ];

          # GitHub runs them for every commit.
          doCheck = false;

          # buildRustPackage builds and installs all programs of the workspace.
          postInstall = ''
            install -Dm644 -t $out/share/applications assets/linux/org.usrutils.usrdeck.desktop
            install -Dm644 assets/logo/usrdeck-icon-dark.svg \
              $out/share/icons/hicolor/scalable/apps/org.usrutils.usrdeck.svg
            install -Dm644 -t $out/lib/udev/rules.d packaging/linux/70-usrdeck.rules
            install -Dm644 -t $out/lib/systemd/user packaging/linux/usrdeckd.service
            substituteInPlace $out/lib/systemd/user/usrdeckd.service \
              --replace-fail /usr/bin/usrdeckd $out/bin/usrdeckd
            mkdir -p $out/share/doc/usrdeck
            python3 tools/license-notices $out/share/doc/usrdeck/third-party-licenses.txt
            for shell in bash fish zsh; do
              $out/bin/usrdeckctl completions $shell > usrdeckctl.$shell
            done
            installShellCompletion --cmd usrdeckctl usrdeckctl.{bash,fish,zsh}
          '';
          # Only usrdeck-web uses GTK.
          dontWrapGApps = true;
          # Function names make crash reports readable.
          dontStrip = true;
          postFixup = ''
            patchelf --add-rpath ${pkgs.lib.makeLibraryPath (libraries pkgs)} $out/bin/usrdeck
            wrapGApp $out/bin/usrdeck-web
          '';

          meta = {
            description = "Editor and daemon for stream controllers";
            homepage = "https://deck.usrutils.org";
            license = pkgs.lib.licenses.eupl12;
            mainProgram = "usrdeck";
            platforms = systems;
          };
        };
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.usrdeck ];
          packages = with pkgs; [
            clippy
            rust-analyzer
            rustfmt
          ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (libraries pkgs);
        };
      });
    };
}
