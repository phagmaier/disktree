{
  description = "Disk usage app for btrfs NixOS machines";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      manifest = lib.importTOML ./Cargo.toml;
      runtimeLibraries = [ pkgs.libGL pkgs.libxkbcommon pkgs.wayland ];
      desktopEntry = pkgs.makeDesktopItem {
        name = "disktree";
        desktopName = "disktree";
        genericName = "Disk usage";
        comment = "See what fills the disk and clean it up";
        exec = "disktree";
        icon = "disktree";
        categories = [ "System" "Filesystem" ];
        keywords = [ "disk" "space" "storage" "usage" "cleanup" "nix" ];
        startupWMClass = "disktree";
      };
    in {
      packages.${system}.default = pkgs.rustPlatform.buildRustPackage {
        pname = manifest.package.name;
        inherit (manifest.package) version;
        outputs = [ "out" "tools" ];
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./Cargo.toml
            ./Cargo.lock
            ./assets
            ./examples
            ./fixtures
            ./scanner
            ./src
            ./tests
          ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        nativeBuildInputs = [ pkgs.copyDesktopItems pkgs.pkg-config ];
        desktopItems = [ desktopEntry ];
        nativeCheckInputs = [ pkgs.btrfs-progs pkgs.util-linux ];
        buildInputs = [ pkgs.sqlite ];
        DISKTREE_WL_COPY = lib.getExe' pkgs.wl-clipboard "wl-copy";
        DISKTREE_GIO = lib.getExe' pkgs.glib "gio";
        cargoBuildFlags = [ "--workspace" "--bins" "--examples" ];
        cargoTestFlags = [ "--workspace" ];
        postInstall = ''
          install -Dm644 -t $out/share/icons/hicolor/scalable/apps assets/disktree.svg
          install -Dm755 -t $tools/bin target/${pkgs.stdenv.hostPlatform.rust.rustcTarget}/release/examples/scan_report
        '';
        postFixup = ''
          patchelf --add-rpath ${lib.makeLibraryPath runtimeLibraries} $out/bin/disktree
        '';
        meta.mainProgram = "disktree";
      };

      nixosModules.default = import ./nix/module.nix self;

      checks.${system}.module = pkgs.testers.runNixOSTest (import ./nix/test.nix self);

      devShells.${system}.default = pkgs.mkShell {
        packages = [
          pkgs.cargo
          pkgs.clippy
          pkgs.grim
          pkgs.pkg-config
          pkgs.rust-analyzer
          pkgs.rustc
          pkgs.rustfmt
        ];
        buildInputs = [ pkgs.sqlite ];
        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibraries;
      };
    };
}
