#include "AirQualityService.h"
#include "CalendarService.h"
#include "ConfigManager.h"
#include "CryptoService.h"
#include "CurrencyService.h"
#include "DataSyncService.h"
#include "DaylightService.h"
#include "DisplayService.h"
#include "FlightService.h"
#include "HardwareService.h"
#include "images.h"
#include "IssService.h"
#include "JsonSerializer.h"
#include "LogService.h"
#include "MoonService.h"
#include "NightModeService.h"
#include "PcMonitorService.h"
#include "PopulationService.h"
#include "ScreenPilot.h"
#include "ClockFaces.h"
#include "StockService.h"
#include "structs.h"
#include "TimeService.h"
#include "UsbLink.h"
#include "VisualizerService.h"
#include "WeatherService.h"

SET_LOOP_TASK_STACK_SIZE(16 * 1024);

// Global Constants
const char* TAG = "Tinytosh";
const char* PREF_NAMESPACE = "tinytosh_config";

// Global Data Structure
AppState appState;

// Forward declarations of callbacks
void handleSingleClick();
void handleDoubleClick();
void handleLongPress();
void handlePcCommand(const String& command);

// Service Instances
ConfigManager configManager(PREF_NAMESPACE);
DisplayService displayService(128, 64, -1);
// The button can be turned off. The PC app's buttons call the same handlers, and always work.
HardwareService hardwareService(
  [] { if (appState.config.button_enabled) handleSingleClick(); },
  [] { if (appState.config.button_enabled) handleDoubleClick(); },
  [] { if (appState.config.button_enabled) handleLongPress(); }
);
TimeService timeService;
CalendarService calendarService;
WeatherService weatherService;
AirQualityService airQualityService;
DaylightService daylightService;
MoonService moonService;
IssService issService;
FlightService flightService;
PopulationService populationService;
CryptoService cryptoService;
CurrencyService currencyService;
StockService stockService;
PcMonitorService pcMonitorService(handlePcCommand);
DataSyncService dataSyncService;
NightModeService nightModeService;

unsigned long lastScreenSwitch = 0;
bool initialSyncDone = false;
bool syncRequested = false;
String syncedDataKey = "";

// Settings the PC app is trying out, only used for previews
Config draftConfig;
bool hasDraft = false;

// What the PC was last told about the screen, see reportScreen()
int reportedScreen = -1;
String reportedVisualizer = "";
unsigned long lastVisualizerPreview = 0;
const unsigned long VISUALIZER_PREVIEW_HOLD_MS = 3000;

// Core Application Logic

void handleScreenNavigation(bool goToPrevious) {
  int activeAction = TimeService::getActiveNightAction(appState.config);
  bool wasScreenOff = nightModeService.wasScreenOff(activeAction);

  if (wasScreenOff) {
    LogService::info(TAG, "Night mode: waking the display temporarily on the primary screen");
    displayService.jumpToFirstEnabledScreen(appState);
    displayService.setContrast(true);
  } else {
    if (nightModeService.isLatched()) {
      displayService.setContrast(activeAction != 0);
    }
    if (goToPrevious) {
      LogService::info(TAG, "Double click: switching to the previous screen");
      displayService.switchToPreviousScreen(appState);
    } else {
      LogService::info(TAG, "Single click: switching to the next screen");
      displayService.switchToNextScreen(appState);
    }
  }

  ScreenPilot::screenPicked();
  lastScreenSwitch = millis();
  nightModeService.recordInteraction();
}

void handleSingleClick() {
  handleScreenNavigation(false);
}

void handleDoubleClick() {
  handleScreenNavigation(true);
}

void handleLongPress() {
  appState.config.screen_auto_cycle = !appState.config.screen_auto_cycle;

  if (appState.config.screen_auto_cycle) {
    LogService::info(TAG, "Auto cycle enabled");
    displayService.drawInfoScreen(icon_unlock, "Auto Cycle On");
    displayService.present();
  } else {
    LogService::info(TAG, "Auto cycle disabled (screen locked)");
    displayService.drawInfoScreen(icon_lock, "Auto Cycle Off");
    displayService.present();
  }
  
  configManager.saveConfig(appState.config);

  delay(1000);

  lastScreenSwitch = millis();
  nightModeService.recordInteraction();
}

// Full Data Sync
void updateAllData() {
  nightModeService.reset();
  dataSyncService.runFullSync(appState);
  syncedDataKey = JsonSerializer::buildDataKey(appState.config);
  displayService.jumpToFirstEnabledScreen(appState);
  lastScreenSwitch = millis();
}

// Tells the PC which screen is on, and whether it has to send the visualizer data
void reportScreen() {
  int screen = displayService.getCurrentScreen();
  if (screen != reportedScreen) {
    UsbLink::send("SCREEN:" + String(screen));
    reportedScreen = screen;
  }

  bool previewing = lastVisualizerPreview != 0 && millis() - lastVisualizerPreview < VISUALIZER_PREVIEW_HOLD_MS;
  String visualizer = (screen == SCREEN_VISUALIZER || previewing) ? VisualizerService::request(previewing && hasDraft ? draftConfig : appState.config) : "VIZ_OFF";
  if (visualizer != reportedVisualizer) {
    UsbLink::send(visualizer);
    reportedVisualizer = visualizer;
  }
}

// Buttons and the preview in the PC app
void handlePcCommand(const String& command) {
  if (command.startsWith("MIRROR:")) {
    // Also the first thing a newly connected PC app sends, so everything is reported again
    displayService.setMirroring(command.endsWith("1"));
    hasDraft = false;
    reportedScreen = -1;
    reportedVisualizer = "";
    displayService.present();
    return;
  }

  if (command.startsWith("DRAFT:")) {
    draftConfig = appState.config;
    hasDraft = command.length() > 6 && JsonSerializer::applySettings(command.c_str() + 6, draftConfig);
    return;
  }

  if (command == "restart") {
    displayService.showOLEDStatus({"\n", "\n", "Restarting..."}, true);
    delay(300);
    ESP.restart();
  }

  if (command == "sync") syncRequested = true;
  if (!initialSyncDone) return;

  if (command.startsWith("PREVIEW:") || command.startsWith("show:")) {
    int screen = command.substring(command.indexOf(':') + 1).toInt();
    if (screen < 0 || screen >= NUM_SCREENS) return;
    if (command.startsWith("show:")) {
      displayService.showScreen(screen, appState);
      ScreenPilot::screenPicked();
      lastScreenSwitch = millis();
      nightModeService.recordInteraction();
      return;
    }
    if (screen == SCREEN_VISUALIZER) lastVisualizerPreview = millis();
    displayService.sendPreview(screen, appState, hasDraft ? draftConfig : appState.config);
    return;
  }

  if (command == "next") handleSingleClick();
  else if (command == "prev") handleDoubleClick();
  else if (command == "lock") handleLongPress();
}

void setup() {
  UsbLink::begin();

  configManager.loadConfig(appState.config);
  appState.config.device_id = UsbLink::deviceId();
  hardwareService.begin(appState.config);

  displayService.begin(appState.config.sda_pin, appState.config.scl_pin);
  delay(3000);

  displayService.showOLEDStatus({"\n", "Waiting for PC...", "\n", "Open the Tinytosh", "PC app", "\n", appState.config.device_id}, true);
}

void loop() {
  hardwareService.tick();

  bool configUpdated = pcMonitorService.handleMessages(appState);
  if (configUpdated) {
    hasDraft = false;
    LogService::info(TAG, "Config received from PC, saving and applying");
    configManager.saveConfig(appState.config);
    if (JsonSerializer::buildDataKey(appState.config) == syncedDataKey) {
      configUpdated = false;
      nightModeService.reset();
      if (!displayService.isScreenEnabled(appState, displayService.getCurrentScreen())) displayService.jumpToFirstEnabledScreen(appState);
    }
  }

  // Nothing to show before the PC has provided the time and the first data
  if (!initialSyncDone && !UsbLink::isConnected()) {
    delay(10);
    return;
  }

  if (!initialSyncDone || configUpdated || syncRequested) {
    initialSyncDone = true;
    syncRequested = false;
    updateAllData();
  }

  if (!nightModeService.isLatched() && ScreenPilot::update(displayService, appState)) lastScreenSwitch = millis();
  reportScreen();

  // 1. Night Latch Logic
  int activeAction = TimeService::getActiveNightAction(appState.config);
  bool justExitedNightMode = nightModeService.update(activeAction, displayService.isOnFirstEnabledScreen(appState));

  if (justExitedNightMode) {
    // If we are exiting mode 2 or 3 (display was off), reset to the main screen
    if (appState.config.night_action >= 2) {
      displayService.jumpToFirstEnabledScreen(appState);
    }
    lastScreenSwitch = millis();
  }

  // 2. Scheduled Data Refresh (Non-Blocking via FreeRTOS Task)
  dataSyncService.maybeStartBackgroundSync(appState, nightModeService.isLatched());

  // 3. Auto Screen Switching Logic
  if (appState.config.screen_auto_cycle && !nightModeService.isLatched() && !ScreenPilot::isHolding(displayService) && displayService.getCurrentScreen() != SCREEN_HELLO) {
    unsigned long intervalMs = appState.config.screen_interval_sec * 1000;

    if (millis() - lastScreenSwitch >= intervalMs) {
      displayService.switchToNextScreen(appState);
      lastScreenSwitch = millis();
    }
  }

  // 4. Screen Redraw & Visual Action Logic
  static bool screenClearedForNight = false;

  bool isTemporarilyAwake = nightModeService.isTemporarilyAwake(activeAction);
  bool shouldDrawScreen = !nightModeService.isScreenOffAction(activeAction) || isTemporarilyAwake;

  if (!shouldDrawScreen) {
    if (!screenClearedForNight) {
      displayService.display.clearDisplay();
      displayService.present();
      screenClearedForNight = true;
      LogService::info(TAG, "Night mode: display off until interaction or morning");
    }
  } else {
    if (screenClearedForNight) {
      screenClearedForNight = false;
      LogService::info(TAG, "Night mode: display back on");
    }

    unsigned long refreshInterval = nightModeService.getRefreshIntervalMs(activeAction);

    bool visualizerFrame = displayService.getCurrentScreen() == SCREEN_VISUALIZER && VisualizerService::hasNewFrame() && !nightModeService.isLatched();

    bool flipFrame = displayService.getCurrentScreen() == SCREEN_TIME && ClockFaces::isAnimating() && !nightModeService.isLatched();

    if (visualizerFrame || flipFrame || nightModeService.isRedrawDue(refreshInterval)) {
      if (nightModeService.isLatched()) {
        if (activeAction == 1 || isTemporarilyAwake) {
          displayService.setContrast(true);
        } else if (activeAction == 0) {
          displayService.setContrast(false);
        }
      } else {
        displayService.setContrast(false);
      }

      displayService.drawCurrentScreen(appState);
      displayService.present();
      nightModeService.markRedrawn();
    }
  }
}
