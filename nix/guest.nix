# The RAM-only reference guest (PRD decision 3): a small kernel and an
# immutable initramfs holding a static busybox and the static transaction
# server as /init (crates/bennu-guest). No block devices, no modules.
#
# Output: bzImage, initrd (uncompressed newc cpio), kernel.config and
# guest-info (kernel release and content hashes, copied into run artifacts).
{
  stdenv,
  runCommand,
  rustPlatform,
  linux_6_18,
  pkgsStatic,
  glibc,
  flex,
  bison,
  bc,
  perl,
  elfutils,
  pkg-config,
  cpio,
  # Cargo workspace source (Cargo.toml, Cargo.lock, crates/).
  workspaceSrc,
  # Extra kernel options on top of guest/kernel.config (the SMP guest).
  extraFragment ? null,
  # Name suffix of the outputs, e.g. "-smp".
  variant ? "",
}:
let
  fragment =
    if extraFragment == null then
      ./guest/kernel.config
    else
      runCommand "bennu-guest${variant}-kernel.config" { } ''
        cat ${./guest/kernel.config} ${extraFragment} > $out
      '';

  kernel = stdenv.mkDerivation {
    pname = "bennu-guest${variant}-kernel";
    inherit (linux_6_18) version src;
    nativeBuildInputs = [
      flex
      bison
      bc
      perl
      elfutils
      pkg-config
    ];
    postPatch = "patchShebangs scripts";
    # Otherwise the build date, user and host end up in the image, and
    # bzImage-sha256 in guest-info would differ between identical builds.
    KBUILD_BUILD_TIMESTAMP = "@1";
    KBUILD_BUILD_USER = "bennu";
    KBUILD_BUILD_HOST = "nix";
    KBUILD_BUILD_VERSION = "1";
    configurePhase = ''
      runHook preConfigure
      make tinyconfig
      scripts/kconfig/merge_config.sh -m .config ${fragment}
      make olddefconfig
      # Kconfig silently drops options whose dependencies are unmet.
      missing=$(grep -E '^(CONFIG_|# CONFIG_)' ${fragment} | grep -vxF -f .config || true)
      if [ -n "$missing" ]; then
        echo "error: kernel options from nix/guest/kernel.config missing after olddefconfig:" >&2
        echo "$missing" >&2
        exit 1
      fi
      runHook postConfigure
    '';
    buildPhase = ''
      runHook preBuild
      make -j"$NIX_BUILD_CORES" bzImage
      runHook postBuild
    '';
    installPhase = ''
      mkdir -p $out
      cp arch/x86/boot/bzImage $out/bzImage
      cp .config $out/kernel.config
      make -s kernelrelease > $out/release
    '';
  };

  # Static (glibc, crt-static) so the initramfs needs no loader or libraries.
  init = rustPlatform.buildRustPackage {
    pname = "bennu-guest";
    version = "0.1.0";
    src = workspaceSrc;
    cargoLock.lockFile = workspaceSrc + "/Cargo.lock";
    cargoBuildFlags = [
      "-p"
      "bennu-guest"
    ];
    # `just test` runs the tests; this only builds the binary.
    doCheck = false;
    buildInputs = [ glibc.static ];
    RUSTFLAGS = "-C target-feature=+crt-static";
    postInstall = ''
      # Captured first, so a readelf failure fails the build, not passes it.
      dyn=$(readelf -d $out/bin/bennu-guest)
      hdr=$(readelf -l $out/bin/bennu-guest)
      if grep -q NEEDED <<<"$dyn" || grep -q INTERP <<<"$hdr"; then
        echo "error: bennu-guest is dynamically linked" >&2
        echo "$dyn" >&2
        exit 1
      fi
    '';
  };

  inherit (pkgsStatic) busybox;

  initrd = runCommand "bennu-guest-initrd" { nativeBuildInputs = [ cpio ]; } ''
    if ! ${busybox}/bin/busybox --list | grep -qx ip; then
      echo "error: busybox has no ip applet" >&2
      exit 1
    fi
    # /dev/console comes from the kernel's built-in initramfs.
    mkdir -p root/bin
    cp ${init}/bin/bennu-guest root/init
    cp ${busybox}/bin/busybox root/bin/busybox
    chmod 0755 root/init root/bin/busybox
    cd root
    find . -exec touch -h -d @1 {} +
    find . -print0 | LC_ALL=C sort -z \
      | cpio --null --create --format=newc --owner=0:0 --reproducible --quiet > $out
  '';
in
runCommand "bennu-guest${variant}-${kernel.version}"
  {
    passthru = { inherit kernel init initrd; };
    meta.platforms = [ "x86_64-linux" ];
  }
  ''
    mkdir -p $out
    ln -s ${kernel}/bzImage $out/bzImage
    ln -s ${kernel}/kernel.config $out/kernel.config
    ln -s ${initrd} $out/initrd
    {
      echo "kernel-release $(cat ${kernel}/release)"
      echo "bzImage-sha256 $(sha256sum < ${kernel}/bzImage | cut -d' ' -f1)"
      echo "initrd-sha256 $(sha256sum < ${initrd} | cut -d' ' -f1)"
      echo "busybox ${busybox.version}"
    } > $out/guest-info
  ''
