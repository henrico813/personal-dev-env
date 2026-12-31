# Clear a hung share

An SMB share can hang so that every read and write on it waits for
good. Remounting it does not help. Ending this PC's SMB session on the
server does. This page sets up `hub watch` to do that for a share on a
Synology NAS, with a root script on the NAS that one sudo rule lets
the watch run.

You need:

- ssh login to the NAS with a key, as a user who may use sudo there.
- The NAS as ssh names it, such as an alias in `~/.ssh/config`. The
  steps call it HOST.
- This PC's IPv4 address as the NAS sees it. The steps call it
  CLIENT.

## Set it up

1. Install the script and its sudo rule on the NAS. Run this in the
   repository. It asks for the NAS password once and prints `ok`:

   ```sh
   bash hub/nas/install HOST CLIENT
   ```

2. Make a probe file on the share, outside any folder that syncs, such
   as a vault. Replace `/media/share` with the share's mount point:

   ```sh
   mkdir -p /media/share/.hub-probe
   echo ok > /media/share/.hub-probe/probe.txt
   ```

3. Write `~/.config/pde/hub-share.toml` with the probe and the clear
   command:

   ```toml
   probe = ["cat", "/media/share/.hub-probe/probe.txt"]
   clear = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "HOST", "sudo", "-n", "/usr/local/bin/endsmbsession"]
   ```

The watch reads the file each minute, so it needs no restart.
[hub full help](../reference/full-help.md#hub-watch) says what the watch
does with it.

## Check it

This command prints the script's path when sudo on the NAS allows
the command:

```sh
ssh -o BatchMode=yes HOST sudo -n -l /usr/local/bin/endsmbsession
```

It does not show that the rule needs no password. The first real
clear shows that.

When a clear fails, the phone gets `Hung share not cleared` with the
command's error, such as `sudo: a password is required`. That error
means the NAS no longer has the sudo rule. Run step 1 again.

The script exits 1 with `no SMB session from CLIENT` when the NAS has
no session from this PC. Check that CLIENT is the address the NAS
sees.

## When clearing stops

The watch clears one hang at most 3 times, 10 minutes apart. When the
share still gives no answer, the phone gets `Share clearing stopped`,
and the watch clears no more until a probe exits 0. Then the share
needs you. `~/.local/state/pde/hub/share-clear.log` holds the last
clear's output.

The share counts as answering again only when a probe exits 0. A
probe that ends with an error, as a read on a soft mount can while
the NAS is down, does not count.

## Undo it

Delete `~/.config/pde/hub-share.toml`, then remove the script and its
rule from the NAS:

```sh
ssh -t HOST sudo rm /usr/local/bin/endsmbsession /etc/sudoers.d/endsmbsession
```
