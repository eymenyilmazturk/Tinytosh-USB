#ifndef PC_MONITOR_SERVICE_H
#define PC_MONITOR_SERVICE_H

#include <Arduino.h>

#include "structs.h"

typedef void (*CommandCallback)(const String& command);

class PcMonitorService {
public:
    explicit PcMonitorService(CommandCallback onCommand);

    // Handles everything the PC app sent since the last call, returns true if the config changed
    bool handleMessages(AppState &state);

private:
    static constexpr const char* TAG = "PcMonitorService";

    static const unsigned long DATA_TIMEOUT_MS = 5000;

    CommandCallback onCommandCb;

    static void parseStats(const String& json, AppState &state);
};

#endif
