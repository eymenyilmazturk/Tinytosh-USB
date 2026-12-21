#ifndef TIME_SERVICE_H
#define TIME_SERVICE_H

#include <Arduino.h>

#include "structs.h"

class TimeService {
public:
    TimeService();
    void syncTime(const String& ianaTimezone);
    bool fetchLocationData(Config& config);
    static String getCurrentTimeShort(String format);
    static String getCurrentTime(String format);
    static String getFullDate();
    static String formatMinsFromMidnight(int mins, String format, bool show_ampm = true);
    static String formatDurationMins(int mins);
    static int parseTimeToMinsFromMidnight(String apiTime, String format = "12");
    static int parseDurationToMins(String apiDuration);
    static String lookupPosixTimezone(const String& ianaTimezone);
    static int getActiveNightAction(const Config& config);

private:
    static constexpr const char* TAG = "TimeService";

    static constexpr const char* LOCATION_API_URL = "http://ip-api.com/json/";
    static const unsigned long TIME_TIMEOUT_MS = 5000;

    static String posixFromUtcOffset(int offsetMin);
    static bool isTimeInWindow(int currentMins, const String& startStr, const String& endStr);
};

#endif