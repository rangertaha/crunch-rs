# The same pattern with crunch-rs and with the original crunch.
set cols 72
set rows 22
set title "crunch-rs"
env TZ=UTC
env PATH=$CRUNCH_DEMO/bin:/usr/local/bin:/usr/bin:/bin
env PS1=\[\e[38;2;187;154;247m\]❯ \[\e[0m\]
sh docs/media/demo.sh setup
sh docs/media/demo.sh clean
cleanup docs/media/demo.sh clean

cd $CRUNCH_DEMO/work
spawn exec bash --norc --noprofile -i
sleep 0.5
type "crunch-rs 3 3 -t @@% | head -11"
enter
sleep 1.5
snapshot docs/images/rs-pattern.png trim
set title "crunch (original)"
type "clear; crunch 3 3 -t @@% | head -11"
enter
wait "ab0" 15
sleep 1
snapshot docs/images/orig-pattern.png trim
