{
  description = "Remus-style checkpoint failover for QEMU/KVM";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
    hyp = {
      url = "github:eisbaw/hyp";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Not in nixpkgs; upstream's flake at a release tag. Its own nixpkgs is
    # kept: its build pins Bun/Node runtimes against that revision.
    backlog.url = "github:MrLesk/Backlog.md/v1.57.4";
  };

  outputs =
    {
      self,
      nixpkgs,
      hyp,
      backlog,
    }:
    let
      # inputs.self.submodules (QEMU submodule, TASK-0003) needs Nix 2.27.
      minNix = "2.27";
      # The rig needs KVM and Linux namespaces; the lab is x86-64.
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      inherit (pkgs) lib;

      lintTools = with pkgs; [
        nixfmt
        deadnix
        statix
        shellcheck
      ];
      rustTools = with pkgs; [
        cargo
        rustc
        rustfmt
        clippy
      ];

      # Runs a Justfile recipe on the tracked sources inside the sandbox, so
      # `nix flake check` and the dev shell share one definition of each gate.
      justCheck =
        recipe:
        pkgs.stdenv.mkDerivation {
          name = "remus-${recipe}";
          src = self;
          cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ./Cargo.lock; };
          nativeBuildInputs = [
            pkgs.just
            pkgs.git
            pkgs.rustPlatform.cargoSetupHook
          ]
          ++ lintTools
          ++ rustTools;
          dontConfigure = true;
          buildPhase = ''
            runHook preBuild
            # Recipes list files with `git ls-files`; src is exactly the tracked set.
            git init -q && git add -A
            just ${recipe}
            runHook postBuild
          '';
          installPhase = "touch $out";
        };
    in
    assert lib.assertMsg (lib.versionAtLeast builtins.nixVersion minNix)
      "remus needs Nix >= ${minNix}, found ${builtins.nixVersion}";
    {
      devShells.${system}.default = pkgs.mkShell {
        packages = [
          pkgs.just
          pkgs.git
          hyp.packages.${system}.default
          backlog.packages.${system}.default
        ]
        ++ lintTools
        ++ rustTools;
      };

      # Lint and unit tests only: e2e needs /dev/kvm and namespaces.
      checks.${system} = {
        lint = justCheck "lint";
        test = justCheck "test";
      };

      formatter.${system} = pkgs.nixfmt;
    };
}
