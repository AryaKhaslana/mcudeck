{
  description = "MCUDeck — Rust CLI and MCP server for Arduino, ESP32, and serial microcontrollers";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in {
      packages = forAllSystems (system:
        let pkgs = import nixpkgs { inherit system; };
        in {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = "mcudeck";
            version = "0.3.0";
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
          };
        });

      devShells = forAllSystems (system:
        let pkgs = import nixpkgs { inherit system; };
        in {
          default = pkgs.mkShell {
            packages = with pkgs; [ rustc cargo rustfmt clippy ];
            shellHook = ''
              export CARGO_HOME="$PWD/.cargo-home"
              export CARGO_TARGET_DIR="$PWD/target"
            '';
          };
        });
    };
}
