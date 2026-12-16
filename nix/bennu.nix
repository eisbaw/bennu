# The shipping package: `bennu` (the node agent, the witness and the roles
# the node runs) built for release without the rig's plants, the systemd
# units, and the fork's QEMU without plants. Lab hosts get it whole by
# `nix copy` (README "Install").
{
  lib,
  rustPlatform,
  # Cargo.toml, Cargo.lock, crates/ and acceptance/ only.
  workspaceSrc,
  # The shipping QEMU (plants off).
  qemu,
}:
assert lib.assertMsg (!qemu.plants) "the shipping package needs the QEMU build without plants";
rustPlatform.buildRustPackage {
  pname = "bennu";
  version = "0.1.0";
  src = workspaceSrc;
  cargoLock.lockFile = workspaceSrc + "/Cargo.lock";
  buildNoDefaultFeatures = true;
  cargoBuildFlags = [
    "-p"
    "bennu-rig"
    "--bin"
    "bennu"
  ];
  # `just test` runs the unit tests; what they need (the rig, KVM) is not
  # in the sandbox, and this build has no plants for them to test.
  doCheck = false;

  postInstall = ''
    ln -s ${lib.getExe qemu} $out/bin/qemu-system-x86_64
    mkdir -p $out/lib/systemd/system
    for u in ${./units}/*.service; do
      substitute "$u" "$out/lib/systemd/system/$(basename "$u")" --subst-var out
    done
  '';

  passthru = { inherit qemu; };

  meta = {
    description = "Bennu: continuous checkpoint failover for QEMU (node agent, witness, units)";
    platforms = [ "x86_64-linux" ];
    mainProgram = "bennu";
  };
}
