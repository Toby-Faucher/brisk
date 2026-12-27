// Runs the real UinputKeyboard of a libvirtualhid checkout against a pipe. A reader plays the kernel's input
// core, which drops an EV_KEY equal to the key's current state: what is left is what a game sees as held.
// Exit 1 when a released key stayed down. Usage: race <repeat interval ms> <seconds>
#include "std.inc" // written by run.sh: the standard headers, before the two defines below
#define private public
#define protected public
#include "platform/linux/uhid_backend.cpp"
#undef private
#undef protected

using namespace std::chrono_literals;

int main(int argc, char **argv) {
  if (argc != 3) return 2;
  const int interval = std::atoi(argv[1]);
  int p[2];
  if (pipe(p) != 0) return 2;
  std::atomic<int> down {0};
  std::thread([&] {
    input_event e;
    while (::read(p[0], &e, sizeof e) == sizeof e) {
      if (e.type == EV_KEY) down = e.value;
    }
  }).detach();

  long releases = 0, stuck = 0, freed = 0;
  lvh::detail::UinputKeyboard kb {p[1]};
  if (interval > 0) kb.start_repeat_thread(interval);
  std::mt19937 rng {1};
  lvh::KeyboardEvent ev {};
  ev.key_code = 0x57;  // W
  const auto key = [&](bool pressed) {
    ev.pressed = pressed;
    static_cast<void>(kb.submit(ev));
  };
  const auto end = std::chrono::steady_clock::now() + std::chrono::seconds(std::atoi(argv[2]));
  while (std::chrono::steady_clock::now() < end) {
    key(true);
    std::this_thread::sleep_for(std::chrono::microseconds(rng() % 200));
    key(false);
    releases++;
    std::this_thread::sleep_for(300us);
    if (!down) continue;
    std::this_thread::sleep_for(200ms);  // four more repeats: nothing lets go of it
    if (!down) continue;
    stuck++;
    key(true);  // the player taps the key
    key(false);
    std::this_thread::sleep_for(2ms);
    freed += !down;
  }
  std::printf("repeat %d ms: %ld releases, %ld left the key down, a tap freed %ld\n", interval, releases, stuck, freed);
  std::fflush(stdout);
  std::_Exit(stuck ? 1 : 0);
}
