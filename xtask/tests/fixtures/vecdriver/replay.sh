#!/bin/sh
set -euC
[ "$1" = -I ]
case "$2" in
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
