"""Starts the worker. The PyInstaller entry point, and `python main.py` from a checkout."""

import os

from kotev_worker.rpc import main

# A long PDF keeps several cores busy for minutes, so everything else on the PC goes first. The app
# asks Windows for the same when it starts the worker.
if hasattr(os, "nice"):
    os.nice(10)

main()
