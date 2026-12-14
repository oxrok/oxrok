# The port of the driver (src/drivers/px_logic). Its C is not sigrok's:
# the one proposed in sigrok pull request 284, which oxrok/libsigrok
# carries, so SIGROK_SRC/libsigrok must be a checkout of that fork's oxrok
# branch.
MAP["src/drivers/px_logic/mod.rs"] = (
    ["libsigrok/src/hardware/px-logic/api.c",
     "libsigrok/src/hardware/px-logic/protocol.c (the acquisition)"],
    INDEPENDENT)
MAP["src/drivers/px_logic/protocol.rs"] = (
    ["libsigrok/src/hardware/px-logic/protocol.c",
     "libsigrok/src/hardware/px-logic/protocol.h",
     "libsigrok/src/hardware/px-logic/api.c (the variants, the rates)"],
    INDEPENDENT)
