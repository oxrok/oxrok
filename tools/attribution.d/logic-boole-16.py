# The port of the driver (src/drivers/logic_boole_16). Its C is not
# sigrok's: the one the board's maker wrote, which oxrok/libsigrok
# carries, so SIGROK_SRC/libsigrok must be a checkout of that fork's oxrok
# branch.
MAP["src/drivers/logic_boole_16/mod.rs"] = (
    ["libsigrok/src/hardware/logic-boole-16/api.c",
     "libsigrok/src/hardware/logic-boole-16/protocol.c (the acquisition)"],
    INDEPENDENT)
MAP["src/drivers/logic_boole_16/protocol.rs"] = (
    ["libsigrok/src/hardware/logic-boole-16/protocol.c",
     "libsigrok/src/hardware/logic-boole-16/protocol.h"],
    INDEPENDENT)
