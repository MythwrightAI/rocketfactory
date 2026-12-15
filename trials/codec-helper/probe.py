"""What this Linux offers a sandboxed helper: printed as one JSON object. Reads only /proc and /sys."""

import ctypes
import json
import os
import platform

libc = ctypes.CDLL(None, use_errno=True)
libc.syscall.restype = ctypes.c_long
SYS_landlock_create_ruleset = 444
LANDLOCK_CREATE_RULESET_VERSION = 1


def read(path):
    try:
        with open(path) as f:
            return f.read().strip()
    except OSError as e:
        return f"unreadable: {e.strerror}"


def status_field(name):
    for line in read("/proc/self/status").splitlines():
        if line.startswith(name + ":"):
            return line.split(":", 1)[1].strip()
    return None


abi = libc.syscall(SYS_landlock_create_ruleset, None, 0, LANDLOCK_CREATE_RULESET_VERSION)
abi_err = ctypes.get_errno()
print(
    json.dumps(
        {
            "kernel": platform.release(),
            "cpus": os.cpu_count(),
            "lsm": read("/sys/kernel/security/lsm"),
            "landlock_abi": abi if abi >= 0 else f"errno {os.strerror(abi_err)}",
            "max_user_namespaces": read("/proc/sys/user/max_user_namespaces"),
            "apparmor_restrict_unprivileged_userns": read("/proc/sys/kernel/apparmor_restrict_unprivileged_userns"),
            "seccomp_actions": read("/proc/sys/kernel/seccomp/actions_avail"),
            "self_seccomp": status_field("Seccomp"),
            "self_no_new_privs": status_field("NoNewPrivs"),
            "uid": os.getuid(),
            "memfd_create": hasattr(os, "memfd_create"),
            "python": platform.python_version(),
        },
        indent=1,
    )
)
