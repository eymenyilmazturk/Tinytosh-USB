#ifndef SCREEN_PILOT_H
#define SCREEN_PILOT_H

#include "DisplayService.h"
#include "structs.h"

// Follows what happens on the PC: opens the game, video or visualizer screen when it starts, if the
// user wants that, and goes back to the screen from before when it ends. A screen that has nothing to
// show gives way to the clock.
class ScreenPilot {
public:
    // Returns true if it changed the screen
    static bool update(DisplayService& display, const AppState& state);

    // The rotation waits while a screen that was opened automatically is on
    static bool isHolding(const DisplayService& display);

    // The user picked a screen, so it stays on for a while even if it is empty
    static void screenPicked();

private:
    static const unsigned long END_GRACE_MS = 2500;  // songs stop for a moment when they change
    static const unsigned long EMPTY_GRACE_MS = 1500;
    static const unsigned long EMPTY_PICKED_GRACE_MS = 15000;
    static const int NONE = -1;

    static int wantedScreen(const AppState& state);
    static void goBack(DisplayService& display, const AppState& state);

    static int opened;
    static int previous;  // shown before the automatic screen opened
    static bool picked;
    static unsigned long endedSince;
    static unsigned long emptySince;
};

#endif
