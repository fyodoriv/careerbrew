#!/bin/sh
set -euC
[ "$1" = -I ]
case "$2" in
    */oracles/rust04_vectors.py)
        [ "$#" = 3 ]
        /bin/cat "${0%/*}/vectors" > "$3"
        ;;
    */oracles/rust04.py)
        case "$3" in
            unicode-version) [ "$#" = 3 ] ;;
            ''|*[!a-z-]*) exit 2 ;;
            *)
                [ "$#" = 4 ]
                /usr/bin/cmp -s "${0%/*}/vectors" "$4"
                ;;
        esac
        /bin/cat "${0%/*}/$3"
        ;;
    */vecdriver/generator.json)
        [ "$#" = 3 ]
        /bin/cat "$2" > "$3"
        ;;
    */vecdriver/driver.json)
        case "$3" in
            unicode-version) [ "$#" = 3 ] ;;
            fold|split)
                [ "$#" = 4 ]
                /usr/bin/cmp -s "${2%/*}/generator.json" "$4"
                ;;
            *) exit 2 ;;
        esac
        /bin/cat "${0%/*}/$3"
        ;;
    *) exit 2 ;;
esac
