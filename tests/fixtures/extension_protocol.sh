#!/bin/sh
# Checked-in extension-protocol fixture: a static dispatcher over
# the three stdio operations. Committed once and never rewritten
# by tests, so direct execution never meets a just-written inode
# (the ETXTBSY trigger class). Behavioral fixtures (hangs, bad
# exits, trailing output) stay generated and run mediated through
# /bin/sh with the script as data.
read -r request
case "$request" in
*parse_target_units*) printf '%s\n' '{"protocol":"nbspec-ext/1","units":[{"name":"Alpha","raw":"### Requirement: Alpha\nBody.\n","scenarios":[],"start_line":5,"end_line":7}]}' ;;
*parse_delta*) printf '%s\n' '{"protocol":"nbspec-ext/1","delta":{"added":[{"name":"Gamma","text":null,"scenarios":[],"raw":"### Requirement: Gamma\nNew.\n","line":5}],"modified":[],"removed":[],"renamed":[]}}' ;;
*check*) printf '%s\n' '{"protocol":"nbspec-ext/1","findings":[]}' ;;
esac
exit 0
