// The first row is current. Every row pins both frozen files during capture.
macro_rules! catalog {
    (($current:literal, $actions:literal, $http:literal, $count:literal, $python:literal),
     $(($past:literal, $old_actions:literal, $old_http:literal, $old_count:literal, $old_python:literal),)*) => {
        pub const REVISION: &str = $current;
        pub const COUNT: usize = $count;
        pub const PYTHON_SOURCES: usize = $python;
        pub const ACTIONS: &str = include_str!(concat!("actions-reference-", $current, ".json"));
        pub const HTTP: &str = include_str!(concat!("http-reference-", $current, ".json"));
        pub const ACTIONS_SHA256: &str = $actions;
        pub const HTTP_SHA256: &str = $http;
        pub const ACTIONS_PATH: &str = concat!("xtask/tests/fixtures/capture/actions-reference-", $current, ".json");
        pub const HTTP_PATH: &str = concat!("xtask/tests/fixtures/capture/http-reference-", $current, ".json");
        pub const PINS: &[(&str, &str)] = &[
            (ACTIONS_PATH, $actions), (HTTP_PATH, $http),
            $((concat!("xtask/tests/fixtures/capture/actions-reference-", $past, ".json"), $old_actions),
              (concat!("xtask/tests/fixtures/capture/http-reference-", $past, ".json"), $old_http),)*
        ];
    };
}
include!("catalog-chain.in");
