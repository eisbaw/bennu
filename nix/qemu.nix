# QEMU built from the ./qemu submodule with the feature set the spikes need.
#
# The same `configureFlags` and `subprojects` drive the incremental dev build
# (`just qemu-build` reads them from the dev shell environment), so the two
# builds cannot drift apart.
{
  lib,
  stdenv,
  fetchgit,
  runCommand,
  # The submodule checkout (a path), read at eval time for the .wrap files.
  qemuDir,
  # The test rig's planted bugs and faults (x-bennu-cut plant-*,
  # x-bennu-release plant-ahead, filter-bennu x-plant-passthrough). Off in
  # the shipping build: any QMP client could open the output gate.
  plants ? false,
  pkg-config,
  meson,
  ninja,
  flex,
  bison,
  perl,
  python3Packages,
  glib,
  pixman,
  zlib,
  libslirp,
}:
let
  # Meson subprojects that are not in the git tree and that this
  # configuration needs (keycodemapdb is mandatory for system emulation;
  # the softfloat pair is built whenever TCG is). The revision is read from
  # the submodule's own .wrap file, so moving the submodule to a release with
  # a different wrap revision fails loudly on the stale hash below.
  wrapRev =
    name:
    let
      lines = lib.splitString "\n" (builtins.readFile (qemuDir + "/subprojects/${name}.wrap"));
      revLines = builtins.filter (l: lib.hasPrefix "revision = " l) lines;
    in
    assert lib.assertMsg (
      builtins.length revLines == 1
    ) "qemu/subprojects/${name}.wrap: expected exactly one 'revision = ' line";
    lib.removePrefix "revision = " (builtins.head revLines);

  wrapHashes = {
    keycodemapdb = "sha256-EQrnBAXQhllbVCHpOsgREzYGncMUPEIoWFGnjo+hrH4=";
    berkeley-softfloat-3 = "sha256-Yflpx+mjU8mD5biClNpdmon24EHg4aWBZszbOur5VEA=";
    berkeley-testfloat-3 = "sha256-inQAeYlmuiRtZm37xK9ypBltCJ+ycyvIeIYZK8a+RYU=";
  };

  fetchWrap =
    name: hash:
    fetchgit {
      url = "https://gitlab.com/qemu-project/${name}.git";
      rev = wrapRev name;
      inherit hash;
    };

  # Ready-to-use subprojects/ tree: upstream sources plus QEMU's
  # packagefiles overlay (meson applies patch_directory only when it
  # downloads a wrap itself, which it never does here).
  subprojects = runCommand "qemu-subprojects" { } (
    lib.concatStrings (
      lib.mapAttrsToList (
        name: hash:
        let
          overlay = qemuDir + "/subprojects/packagefiles/${name}";
        in
        ''
          mkdir -p $out/${name}
          cp -r --no-preserve=mode ${fetchWrap name hash}/. $out/${name}/
        ''
        + lib.optionalString (builtins.pathExists overlay) ''
          cp -r --no-preserve=mode ${overlay}/. $out/${name}/
        ''
      ) wrapHashes
    )
  );

  # Explicit feature list: --without-default-features turns every "auto"
  # feature off, so the result does not depend on what the build
  # environment happens to provide.
  configureFlags = [
    "--target-list=x86_64-softmmu"
    "--without-default-features"
    "--disable-download"
    "--disable-werror"
    "--enable-kvm"
    "--enable-tcg"
    "--enable-slirp"
    "--enable-pixman"
    "--enable-replication"
    "--enable-colo-proxy"
    "--audio-drv-list="
  ]
  ++ lib.optional plants "--enable-bennu-plants";
in
stdenv.mkDerivation {
  pname = if plants then "qemu-bennu-rig" else "qemu-bennu";
  version = lib.fileContents (qemuDir + "/VERSION");
  # qemuDir is only the qemu/ subtree, so edits elsewhere never rebuild QEMU.
  # (Not cleanSource: Nix already passes only tracked files, and cleanSource
  # would silently drop tracked *.so files such as linux-user vdso images.)
  src = qemuDir;
  inherit configureFlags;

  nativeBuildInputs = [
    pkg-config
    meson
    ninja
    flex
    bison
    perl
    # mkvenv.py finds the nixpkgs meson through the python setup hook;
    # without it QEMU falls back to its vendored meson wheel.
    python3Packages.python
    python3Packages.distlib
    python3Packages.setuptools
    python3Packages.wheel
  ];
  buildInputs = [
    glib
    pixman
    zlib
    libslirp
  ];

  # QEMU's configure drives meson itself and wants make as the entry point.
  dontUseMesonConfigure = true;
  dontUseNinjaBuild = true;
  dontUseNinjaInstall = true;
  dontUseNinjaCheck = true;
  dontAddStaticConfigureFlags = true;
  enableParallelBuilding = true;

  postPatch = ''
    cp -r --no-preserve=mode ${subprojects}/. subprojects/
    # Scripts run directly at build time; the rest of the tree (tests) is not needed.
    patchShebangs scripts
  '';
  preConfigure = ''
    unset CPP
  '';

  passthru = { inherit configureFlags subprojects plants; };

  meta = {
    description = "QEMU from the bennu submodule (x86_64-softmmu, KVM, COLO proxy, replication)";
    license = lib.licenses.gpl2Plus;
    platforms = [ "x86_64-linux" ];
    mainProgram = "qemu-system-x86_64";
  };
}
