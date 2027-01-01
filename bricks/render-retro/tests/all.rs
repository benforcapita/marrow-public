// One program for every test file of this crate. To run one file:
// cargo test -p render-retro --test all flat::
mod deep;
mod enlarge;
mod flat;
mod maps_and_text;
// The stage that the four files share. It holds no test.
mod stage;
