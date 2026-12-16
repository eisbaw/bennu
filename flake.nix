{
  description = "Bennu: continuous checkpoint failover for QEMU/KVM";

  inputs = {
    # Include the QEMU submodule in the flake source (Nix >= 2.27).
    self.submodules = true;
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
      nixpkgs,
      hyp,
      backlog,
      ...
    }:
    let
      # inputs.self.submodules (the QEMU submodule) needs Nix 2.27.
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
      # The local namespace rig (crates/bennu-rig) runs these; pinned here so
      # it never picks up whatever the host has on PATH.
      rigTools = with pkgs; [
        iproute2
        util-linux
        tcpdump
        procps
        iputils
        # TASK-0141: the rig's WireGuard tunnel and its source filter
        wireguard-tools
        nftables
        coreutils
      ];

      # Without an initialised submodule ./qemu is an empty directory.
      qemu =
        assert lib.assertMsg (builtins.pathExists ./qemu/VERSION)
          "qemu/ submodule is not initialised: run `git submodule update --init qemu`";
        pkgs.callPackage ./nix/qemu.nix { qemuDir = ./qemu; };

      # The rig's QEMU: the same build with the planted bugs and faults the
      # rig's plant journeys need. The dev build (`just qemu-build`) uses it.
      qemu-rig = qemu.override { plants = true; };

      # The Rust workspace alone, so edits elsewhere do not rebuild the guest.
      workspaceSrc = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./Cargo.lock
          ./crates
        ];
      };

      # The RAM-only reference guest: kernel + initramfs with the static
      # transaction server as init.
      guest = pkgs.callPackage ./nix/guest.nix { inherit workspaceSrc; };

      # The shipping package (no plants): `bennu`, its systemd units and
      # the shipping QEMU; what a lab host gets by `nix copy`.
      bennu = pkgs.callPackage ./nix/bennu.nix {
        inherit qemu;
        # The rig's crate embeds acceptance/ files (include_str!).
        workspaceSrc = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./Cargo.toml
            ./Cargo.lock
            ./crates
            ./acceptance
          ];
        };
      };

      # The same guest with an SMP kernel (several vCPUs), for the scale
      # sweep; the gate keeps the uniprocessor reference guest.
      guest-smp = guest.override {
        extraFragment = ./nix/guest/kernel-smp.config;
        variant = "-smp";
      };

      # Runs a Justfile recipe on the tracked sources inside the sandbox, so
      # `nix flake check` and the dev shell share one definition of each gate.
      justCheck =
        recipe:
        pkgs.stdenv.mkDerivation {
          name = "bennu-${recipe}";
          # The QEMU submodule is excluded: recipes never lint it (and inside the
          # sandbox it would be one big untracked tree), and QEMU edits must
          # not rerun these checks.
          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.difference ./. ./qemu;
          };
          cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ./Cargo.lock; };
          nativeBuildInputs = [
            pkgs.just
            pkgs.git
            pkgs.rustPlatform.cargoSetupHook
          ]
          ++ lintTools
          ++ rustTools;
          dontConfigure = true;
          # Recipes that need commit history (absent here) report that they did not run.
          BENNU_NIX_SANDBOX = "1";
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
      "bennu needs Nix >= ${minNix}, found ${builtins.nixVersion}";
    {
      packages.${system} = {
        inherit
          bennu
          qemu
          qemu-rig
          guest
          guest-smp
          ;
        default = bennu;
        # The units under systemd in a NixOS VM: start, restart after kill -9,
        # the lease read back by a restarted witness (`just units-test`).
        units-test = pkgs.testers.runNixOSTest (import ./nix/units-test.nix { inherit bennu; });
      };

      devShells.${system}.default = pkgs.mkShell {
        # QEMU's build inputs, so `just qemu-build` uses the same toolchain.
        inputsFrom = [ qemu-rig ];
        # Read by `just qemu-build`: one definition for both QEMU builds.
        QEMU_CONFIGURE_FLAGS = lib.escapeShellArgs qemu-rig.configureFlags;
        QEMU_SUBPROJECTS = qemu-rig.subprojects;
        packages = [
          pkgs.just
          pkgs.git
          # QEMU's checkpatch.pl (just checkpatch)
          pkgs.perl
          # systemd-analyze verify of the shipping units (just release-check)
          pkgs.systemd
          hyp.packages.${system}.default
          backlog.packages.${system}.default
        ]
        ++ lintTools
        ++ rustTools
        ++ rigTools;
      };

      # Lint and unit tests only: e2e needs /dev/kvm and namespaces.
      checks.${system} = {
        lint = justCheck "lint";
        test = justCheck "test";
      };

      formatter.${system} = pkgs.nixfmt;
    };
}
