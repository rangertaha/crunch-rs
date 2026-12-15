# Charsets, a size estimate, patterns, permutations and split output.
set cols 90
set rows 26
set title "crunch-rs"
output docs/videos/demo.mp4
gif docs/images/demo.gif 0 60
env TZ=UTC
env PATH=$CRUNCH_DEMO/bin:/usr/local/bin:/usr/bin:/bin
env PS1=\[\e[38;2;122;162;247m\]~/wordlists\[\e[0m\] \[\e[38;2;187;154;247m\]❯ \[\e[0m\]
cleanup docs/media/demo.sh clean
sh docs/media/demo.sh setup
sh docs/media/demo.sh clean

cd $CRUNCH_DEMO/work
spawn exec bash --norc --noprofile -i
sleep 1
type "crunch-rs 1 2 abc | column -c 80"
enter
sleep 3
snapshot docs/images/generate.png trim
type "clear; crunch-rs 1 8 --count"
enter
sleep 3
snapshot docs/images/count.png trim
type "clear; crunch-rs 3 3 abc + 123 '!@#' -t @%^ | head -8"
enter
sleep 3
snapshot docs/images/pattern.png trim
type "clear; crunch-rs -p dog cat bird"
enter
sleep 3
snapshot docs/images/permute.png trim
type "clear; crunch-rs 1 5 abcdefgh -b 100kb -o START -z gzip"
enter
sleep 1.5
type "du -h *; gzip -dc a-*.gz | awk 'NR <= 4'"
enter
sleep 4
snapshot docs/images/parts.png trim
