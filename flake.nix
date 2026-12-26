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
    in {
      packages.${system}.default = pkgs.rustPlatform.buildRustPackage {
        pname = manifest.package.name;
        inherit (manifest.package) version;
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./Cargo.toml
            ./Cargo.lock
            ./assets
            ./examples
            ./fixtures
            ./src
            ./tests
          ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        postFixup = ''
          patchelf --add-rpath ${lib.makeLibraryPath runtimeLibraries} $out/bin/disktree
        '';
        meta.mainProgram = "disktree";
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = [
          pkgs.cargo
          pkgs.clippy
          pkgs.grim
          pkgs.rust-analyzer
          pkgs.rustc
          pkgs.rustfmt
        ];
        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibraries;
      };
    };
}
