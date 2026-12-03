{
  description = "Discord REST API を操作する CLI";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      lib = nixpkgs.lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "discord-cli";
          version = (lib.importTOML ./Cargo.toml).package.version;

          # .claude/ や .github/ を含めない。
          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./src
            ];
          };

          cargoLock.lockFile = ./Cargo.lock;

          # テストが twilight の Client を作り、nix の sandbox に無いシステムの CA 証明書を読もうとして落ちる。
          # テストは CI の rust job で回す。
          doCheck = false;

          meta = {
            description = "Discord REST API を操作する CLI";
            mainProgram = "discord";
          };
        };
      });

      checks = forAllSystems (pkgs: {
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      });
    };
}
