#include "ScreenPilot.h"

int ScreenPilot::opened = NONE;
int ScreenPilot::previous = NONE;
bool ScreenPilot::picked = false;
unsigned long ScreenPilot::endedSince = 0;
unsigned long ScreenPilot::emptySince = 0;

int ScreenPilot::wantedScreen(const AppState& state) {
    const Config& config = state.config;
    if (config.show_game && config.auto_game && state.game.active) return SCREEN_GAME;
    if (config.show_video && config.auto_video && state.media.isVideo()) return SCREEN_VIDEO;
    if (config.show_visualizer && config.auto_visualizer && state.audio_playing && state.media.status == "playing") return SCREEN_VISUALIZER;
    return NONE;
}

// Back to the screen that was on before the automatic one, or the clock if that one is gone
void ScreenPilot::goBack(DisplayService& display, const AppState& state) {
    int target = previous;
    previous = NONE;
    if (target != NONE && display.isScreenEnabled(state, target)) display.showScreen(target, state);
    else display.showHomeScreen(state);
}

bool ScreenPilot::update(DisplayService& display, const AppState& state) {
    int current = display.getCurrentScreen();
    int wanted = wantedScreen(state);

    if (wanted != NONE) {
        endedSince = 0;
    } else if (opened != NONE) {
        if (endedSince == 0) endedSince = millis();
        if (millis() - endedSince < END_GRACE_MS) return false;
    }

    if (wanted != opened) {
        bool wasOnOpened = opened != NONE && current == opened;
        // A game over a video keeps the screen from before the video; one the user picked meanwhile replaces it
        if (wanted != NONE && !wasOnOpened && current != wanted) previous = current;
        opened = wanted;
        if (wanted != NONE) {
            picked = false;
            display.showScreen(wanted, state);
            return display.getCurrentScreen() != current;
        }
        if (wasOnOpened) {
            goBack(display, state);
            return display.getCurrentScreen() != current;
        }
        previous = NONE;
    }

    if (!display.isHiddenAsEmpty(state, current)) {
        emptySince = 0;
        // Its content is here, so from now on it closes as soon as that ends
        picked = false;
        return false;
    }
    if (emptySince == 0) emptySince = millis();
    if (millis() - emptySince < (picked ? EMPTY_PICKED_GRACE_MS : EMPTY_GRACE_MS)) return false;

    emptySince = 0;
    picked = false;
    display.showHomeScreen(state);
    return display.getCurrentScreen() != current;
}

bool ScreenPilot::isHolding(const DisplayService& display) {
    return opened != NONE && display.getCurrentScreen() == opened;
}

void ScreenPilot::screenPicked() {
    picked = true;
    emptySince = 0;
}
