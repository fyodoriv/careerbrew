# The unit test map

`unit-test-map.csv` has one row for each Python file under `tests/unit/`.
`unit-test-proofs.csv` names a native test for each Python test function.
`cargo xtask check-unit-test-map` reads both.

When a Python file is deleted, its rows go with it.
The native tests that those rows named are then protected by the gate only: the map no longer notices if one is removed.
