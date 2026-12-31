"""Starts the worker. The PyInstaller entry point, and `python main.py` from a checkout."""

import os


def _run() -> None:
    # Bound BLAS/OpenMP pools before importing heavy worker modules so background PDF jobs share cores.
    default_threads = str(max(1, min(4, (os.cpu_count() or 2) // 2)))
    for env_var in (
        "OMP_NUM_THREADS",
        "OPENBLAS_NUM_THREADS",
        "MKL_NUM_THREADS",
        "NUMEXPR_NUM_THREADS",
        "VECLIB_MAXIMUM_THREADS",
    ):
        os.environ.setdefault(env_var, default_threads)
    # A long PDF keeps several cores busy for minutes, so everything else on the PC goes first. The app
    # asks Windows for the same when it starts the worker.
    if hasattr(os, "nice"):
        os.nice(10)
    from kotev_worker.rpc import main  # noqa: PLC0415 - must run after env thread caps

    main()


_run()
