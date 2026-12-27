self:
{ pkgs, ... }:
{
  name = "disktree";

  nodes.machine = {
    imports = [ self.nixosModules.default ];
    programs.disktree.enable = true;
    programs.sway.enable = true;
    hardware.graphics.enable = true;
    users.users.alice = {
      isNormalUser = true;
      uid = 1000;
      extraGroups = [ "wheel" ];
    };
    users.users.bob.isNormalUser = true;
    environment.systemPackages = [
      self.packages.${pkgs.stdenv.hostPlatform.system}.default.tools
      pkgs.compsize
      pkgs.desktop-file-utils
      pkgs.grim
    ];
    boot.supportedFilesystems = [ "btrfs" "vfat" ];
    boot.initrd.systemd.initrdBin = [ pkgs.btrfs-progs ];
    virtualisation = {
      memorySize = 2048;
      cores = 4;
      emptyDiskImages = [ 64 ];
      useDefaultFilesystems = false;
      rootDevice = "/dev/vda";
      fileSystems."/" = {
        device = "/dev/vda";
        fsType = "btrfs";
        autoFormat = true;
        options = [ "compress=zstd:1" ];
      };
      fileSystems."/boot" = {
        device = "/dev/vdb";
        fsType = "vfat";
        autoFormat = true;
        options = [ "umask=0077" ];
      };
    };
  };

  testScript = ''
    import re

    scanner = "/run/wrappers/bin/disktree-scan"

    def as_alice(command):
        return f"su alice -c '{command}'"

    machine.wait_for_unit("multi-user.target")
    machine.succeed(
        "mkdir -m 700 /srv/private",
        "head -c 5M /dev/urandom > /srv/private/random",
        "head -c 20M /dev/zero > /srv/private/zeros",
        "mkdir /srv/many && cd /srv/many && seq 1 20000 | xargs touch",
        "head -c 3M /dev/urandom > /boot/kernel",
        "sync",
    )

    with subtest("The launcher finds the app and its icon"):
        entry = "/run/current-system/sw/share/applications/disktree.desktop"
        machine.succeed(
            f"desktop-file-validate {entry}",
            f"grep -x Exec=disktree {entry}",
            f"grep -x Icon=disktree {entry}",
            f"grep -x StartupWMClass=disktree {entry}",
            "test -s /run/current-system/sw/share/icons/hicolor/scalable/apps/disktree.svg",
        )
        machine.fail(f"grep MimeType {entry}")

    with subtest("Only wheel can start the scanner, and it takes no options"):
        machine.fail(f"su bob -c {scanner}")
        machine.fail(as_alice(f"{scanner} /etc/shadow"))

    with subtest("Folders alice can't open are measured after compression"):
        machine.fail(as_alice("ls /srv/private"))
        report = machine.succeed(as_alice(f"scan_report {scanner} -- /srv/private /boot/kernel"))
        print(report)
        assert "Limits" not in report
        expected = machine.succeed("compsize -b /srv/private | awk \"/^TOTAL/{print \\$3}\"").strip()
        assert re.search(rf"^ *{expected}  /srv/private$", report, re.M), expected
        assert re.search(r"^ *3145728  /boot/kernel$", report, re.M)

    with subtest("While running it has no extra access and can't be inspected"):
        machine.succeed(as_alice(f"{scanner} | sleep 600 >/dev/null 2>&1 &"))
        machine.wait_until_succeeds("grep -q 'CapPrm:.*0000000000000000' /proc/$(pgrep -x disktree-scan)/status")
        status = machine.succeed("cat /proc/$(pgrep -x disktree-scan)/status")
        for capabilities in ["CapInh", "CapPrm", "CapEff", "CapAmb"]:
            assert re.search(rf"^{capabilities}:\t0+$", status, re.M), status
        machine.fail(as_alice("ls /proc/$(pgrep -x disktree-scan)/fd"))

    with subtest("It exits when nothing reads its output"):
        machine.succeed("pkill -x sleep")
        machine.wait_until_fails("pgrep -x disktree-scan", timeout=10)

    with subtest("Closing the window leaves no process"):
        environment = "XDG_RUNTIME_DIR=/run/user/1000 WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1"
        machine.succeed("loginctl enable-linger alice")
        machine.wait_for_file("/run/user/1000/bus")
        machine.succeed(as_alice(f"{environment} sway >/tmp/sway.log 2>&1 &"))
        machine.wait_for_file("/run/user/1000/wayland-1")
        window = "XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-1"
        machine.succeed(as_alice(f"{window} disktree >/tmp/disktree.log 2>&1 &"))
        message = "XDG_RUNTIME_DIR=/run/user/1000 swaymsg -s /run/user/1000/sway-ipc.*.sock"
        machine.wait_until_succeeds(as_alice(f"{message} -t get_tree") + " | grep -q '\"app_id\": \"disktree\"'", timeout=60)
        machine.sleep(3)
        machine.succeed(as_alice(f"{window} grim /tmp/window.png"))
        machine.copy_from_machine("/tmp/window.png")
        folder = "/home/alice/.local/state/disktree"
        scans = f"find {folder} -name '*.scan'"
        machine.wait_until_succeeds(f"test $({scans} | wc -l) = 2", timeout=60)
        machine.succeed(as_alice(f"{message} [app_id=disktree] kill"))
        machine.wait_until_fails("pgrep disktree", timeout=10)

    with subtest("Scans are saved for alice only and the next launch replaces the newest, not the day's first"):
        owners = machine.succeed(f"{scans} -exec stat -c '%a %U' {{}} +").splitlines()
        assert owners == ["600 alice"] * 2, owners
        first, second = machine.succeed(f"{scans} | sort").splitlines()
        machine.succeed(as_alice(f"{window} disktree >/tmp/disktree.log 2>&1 &"))
        machine.wait_until_succeeds(f"test ! -e {second} && test $({scans} | wc -l) = 2", timeout=60)
        machine.succeed(f"test -e {first}")
        machine.succeed(as_alice(f"{message} [app_id=disktree] kill"))
        machine.wait_until_fails("pgrep disktree", timeout=10)
  '';
}
