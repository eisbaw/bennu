# The shipping units under systemd, in one NixOS VM (`just units-test`):
# the witness and a standby node start from the package's own unit files;
# a kill -9 of either is restarted by systemd (Restart=on-failure), the
# node's QEMU goes with it (one cgroup), the restarted witness reads its
# lease back from its state file. Failover itself is the rig's business
# (`just e2e`, `node-restart-*`): here QEMU runs under TCG, never boots a
# guest (a standby stays paused), and there is no peer.
{ bennu }:
let
  vm = "/var/lib/bennu-node/vm";
  sock = s: "unix:${s},server=on,wait=off";
  qemuArgs = [
    "${bennu}/bin/qemu-system-x86_64"
    "-machine"
    "q35,memory-backend=ram0"
    "-accel"
    "tcg"
    "-m"
    "64M"
    "-nodefaults"
    "-no-user-config"
    "-display"
    "none"
    "-object"
    "memory-backend-file,id=ram0,size=64M,mem-path=guest.ram,share=on"
    "-netdev"
    "user,id=net0"
    "-device"
    "virtio-net-pci,netdev=net0,romfile="
  ]
  ++
    builtins.concatMap
      (s: [
        "-qmp"
        (sock s)
      ])
      [
        "qmp.sock"
        "supervisor.sock"
        "gate.sock"
        "liveness.sock"
        "queue.sock"
      ];
  nodeConf = ''
    name b
    role standby
    dir /var/lib/bennu-node
    vm-dir ${vm}
    ram-file /dev/shm/bennu-b.ram
    ram-bytes 67108864
    store /dev/shm/bennu-b
    status /var/lib/bennu-node/status
    listen 127.0.0.1:7100
    peer 127.0.0.1:7101
    heartbeat 127.0.0.1:7102
    peer-heartbeat 127.0.0.1:7103
    witness 127.0.0.1:7000
    uplink lo
  ''
  + builtins.concatStringsSep "" (map (a: "qemu-arg ${a}\n") qemuArgs);
in
{
  name = "bennu-units";
  nodes.machine = _: {
    systemd = {
      packages = [ bennu ];
      # NixOS ignores a packaged unit's [Install]; this is its WantedBy.
      services.bennu-node.wantedBy = [ "multi-user.target" ];
      services.bennu-witness.wantedBy = [ "multi-user.target" ];
    };
    environment.etc."bennu/node.conf".text = nodeConf;
    environment.etc."bennu/witness.env".text = ''
      BENNU_WITNESS_ARGS=--listen 127.0.0.1:7000 --state /var/lib/bennu/witness.state --log /var/log/bennu/witness.log --fence-agent 127.0.0.1:7001 --init-holder a
    '';
    virtualisation.memorySize = 1024;
  };
  testScript = ''
    node_log = "/var/lib/bennu-node/node-b.log"

    def main_pid(unit):
        return int(machine.succeed(f"systemctl show -p MainPID --value {unit}").strip())

    def restarted(unit, old):
        machine.wait_until_succeeds(
            f"p=$(systemctl show -p MainPID --value {unit}); [ $p != 0 ] && [ $p != {old} ]", timeout=60)
        machine.wait_for_unit(unit)

    def count(pattern):
        return int(machine.succeed(f"grep -c '{pattern}' {node_log} || true").strip())

    machine.wait_for_unit("bennu-witness.service")
    machine.wait_for_unit("bennu-node.service")
    machine.wait_until_succeeds(f"grep -q 'role standby term 1' {node_log}", timeout=120)
    machine.wait_until_succeeds("test -s ${vm}/qemu.pid", timeout=60)
    machine.succeed(f"grep -q 'lease 1 a' {node_log}")
    # The operator's view of the standby (TASK-0142): healthy, exit 0.
    out = machine.succeed("${bennu}/bin/bennu status --config /etc/bennu/node.conf")
    assert "role standby" in out and "healthy yes" in out, out

    with subtest("node: the detector thread, and no other, runs SCHED_FIFO 10"):
        # TASK-0177: class, priority and name of every thread in the unit.
        cg = machine.succeed("systemctl show -p ControlGroup --value bennu-node").strip()
        rt = "for p in $(cat /sys/fs/cgroup" + cg + "/cgroup.procs); do ps -Lo cls=,rtprio=,comm= -p $p; done | awk '$1 != \"TS\"'"
        machine.wait_until_succeeds(rt + " | grep -q detector", timeout=60)
        threads = machine.succeed(rt).split("\n")
        assert [t.split() for t in threads if t.strip()] == [["FF", "10", "detector"]], threads

    with subtest("node: kill -9 ends its QEMU and systemd restarts the node"):
        qemu = machine.succeed("cat ${vm}/qemu.pid").strip()
        old = main_pid("bennu-node.service")
        machine.succeed(f"kill -9 {old}")
        machine.wait_until_succeeds(f"! kill -0 {qemu}", timeout=30)
        restarted("bennu-node.service", old)
        machine.wait_until_succeeds(f"[ $(grep -c 'role standby term 1' {node_log}) -ge 2 ]", timeout=120)
        machine.succeed("[ $(systemctl show -p NRestarts --value bennu-node) = 1 ]")

    with subtest("witness: kill -9 is restarted and serves the lease it had"):
        state = machine.succeed("cat /var/lib/bennu/witness.state")
        old = main_pid("bennu-witness.service")
        machine.succeed(f"kill -9 {old}")
        restarted("bennu-witness.service", old)
        assert machine.succeed("cat /var/lib/bennu/witness.state") == state, "the witness state changed"
        leases = count("lease 1 a")
        machine.succeed("systemctl restart bennu-node")
        machine.wait_until_succeeds(f"[ $(grep -c 'lease 1 a' {node_log}) -gt {leases} ]", timeout=60)

    with subtest("stopping the node stops its QEMU"):
        machine.wait_until_succeeds("test -s ${vm}/qemu.pid", timeout=60)
        machine.succeed("systemctl stop bennu-node")
        machine.fail("pgrep -x qemu-system-x86")
  '';
}
