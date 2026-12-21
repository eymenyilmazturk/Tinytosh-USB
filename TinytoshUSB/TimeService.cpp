#include "TimeService.h"

#include <ArduinoJson.h>
#include <time.h>

#include "HttpService.h"
#include "LogService.h"
#include "UsbLink.h"
#include "zones.h"

TimeService::TimeService() {}

bool TimeService::fetchLocationData(Config& config) {
  if (!config.auto_detect) {
    LogService::info(TAG, "Auto-detect is off, skipping location lookup");
    return true;
  }

  HttpRequest request(LOCATION_API_URL);

  DynamicJsonDocument doc(1024);
  if (!HttpService::getJson(TAG, request, doc)) return false;

  if (doc["status"] != "success") {
    LogService::failed(TAG, "location lookup status '%s', message: %s", doc["status"].as<String>().c_str(), doc["message"].as<String>().c_str());
    return false;
  }

  config.latitude = doc["lat"].as<float>();
  config.longitude = doc["lon"].as<float>();
  config.timezone = doc["timezone"].as<String>();
  config.city = doc["city"].as<String>();
  config.country = doc["country"].as<String>();
  config.country_code = doc["countryCode"].as<String>();

  LogService::ok(TAG, "Location: %s, %s (%s), Lat: %.4f, Lon: %.4f, TZ: %s",
                 config.city.c_str(), config.country.c_str(), config.country_code.c_str(), config.latitude, config.longitude, config.timezone.c_str());
  return true;
}


String TimeService::lookupPosixTimezone(const String& ianaTimezone) {
  String needle = "\"" + ianaTimezone + "\":";
  const char* match = strstr(POSIX_TIMEZONE_MAP, needle.c_str());
  if (match) {
    const char* valueStart = match + needle.length();
    while (*valueStart == ' ' || *valueStart == '\t') valueStart++;
    if (*valueStart == '"') {
      valueStart++;
      const char* valueEnd = strchr(valueStart, '"');
      if (valueEnd) {
        String timezone;
        timezone.reserve(valueEnd - valueStart);
        for (const char* p = valueStart; p < valueEnd; p++) timezone += *p;
        return timezone;
      }
    }
  }
  return "";
}

String TimeService::posixFromUtcOffset(int offsetMin) {
  // POSIX rules count west of Greenwich as positive, the opposite of a UTC offset
  char sign = offsetMin >= 0 ? '+' : '-';
  char posixSign = offsetMin >= 0 ? '-' : '+';
  int minutes = abs(offsetMin);
  char rule[32];
  snprintf(rule, sizeof(rule), "<%c%02d%02d>%c%d:%02d", sign, minutes / 60, minutes % 60, posixSign, minutes / 60, minutes % 60);
  return String(rule);
}

void TimeService::syncTime(const String& ianaTimezone) {
  bool timeReady = UsbLink::waitForTime(TIME_TIMEOUT_MS);

  // Without a known location (first start while the PC is offline) use the PC's own UTC offset
  String posixTimezone = lookupPosixTimezone(ianaTimezone);
  if (posixTimezone.length() == 0) posixTimezone = posixFromUtcOffset(UsbLink::utcOffsetMin());

  setenv("TZ", posixTimezone.c_str(), 1);
  tzset();
  LogService::info(TAG, "Timezone rule: %s", posixTimezone.c_str());

  if (timeReady) {
    LogService::ok(TAG, "Time received from PC: %s %s", getFullDate().c_str(), getCurrentTimeShort("24").c_str());
  } else {
    LogService::failed(TAG, "PC app did not send the time");
  }
}

String TimeService::getCurrentTimeShort(String format) {
    time_t now = time(nullptr);
    struct tm timeinfo;
    localtime_r(&now, &timeinfo);
    
    char time_str[12];
    if (format == "12") {
        strftime(time_str, sizeof(time_str), "%I:%M", &timeinfo);
    } else {
        strftime(time_str, sizeof(time_str), "%H:%M", &timeinfo);
    }
    return String(time_str);
}

String TimeService::getCurrentTime(String format) {
    time_t now = time(nullptr);
    struct tm timeinfo;
    localtime_r(&now, &timeinfo);
    
    char time_str[24];
    if (format == "12") {
        strftime(time_str, sizeof(time_str), "%I:%M %d %b", &timeinfo);
    } else {
        strftime(time_str, sizeof(time_str), "%H:%M %d %b", &timeinfo);
    }
    return String(time_str);
}

String TimeService::getFullDate() {
  struct tm timeinfo;
  if (!getLocalTime(&timeinfo)) return "No Date";
  
  char buffer[32];
  strftime(buffer, sizeof(buffer), "%A, %b %d", &timeinfo);
  return String(buffer);
}

String TimeService::formatMinsFromMidnight(int mins, String format, bool show_ampm) {
  if (mins == -1) return "--:--";
  int h = mins / 60;
  int m = mins % 60;
  char buf[12];
  
  if (format == "24") {
    snprintf(buf, sizeof(buf), "%02d:%02d", h, m);
  } else {
    int displayH = h % 12;
    if (displayH == 0) displayH = 12;
    
    if (show_ampm) {
      const char* ampm = (h >= 12) ? "PM" : "AM";
      snprintf(buf, sizeof(buf), "%02d:%02d %s", displayH, m, ampm);
    } else {
      snprintf(buf, sizeof(buf), "%02d:%02d", displayH, m);
    }
  }
  return String(buf);
}

String TimeService::formatDurationMins(int mins) {
  if (mins == -1) return "--";
  char buf[12];
  snprintf(buf, sizeof(buf), "%dh %dm", mins / 60, mins % 60);
  return String(buf);
}

int TimeService::parseTimeToMinsFromMidnight(String apiTime, String format) {
  if (format == "24") {
    if (apiTime.length() < 5) return -1;
    int hour = apiTime.substring(0, 2).toInt();
    int minute = apiTime.substring(3, 5).toInt();
    return hour * 60 + minute;
  } else if (format == "12") {
    if (apiTime.length() < 8) return -1; 
    int spaceIdx = apiTime.indexOf(' ');
    if (spaceIdx == -1) return -1;
    String timePart = apiTime.substring(0, spaceIdx);
    String ampm = apiTime.substring(spaceIdx + 1);
    ampm.toUpperCase();
    
    int firstColon = timePart.indexOf(':');
    int secondColon = timePart.indexOf(':', firstColon + 1);
    if (firstColon == -1 || secondColon == -1) return -1;
    
    int hour = timePart.substring(0, firstColon).toInt();
    int minute = timePart.substring(firstColon + 1, secondColon).toInt();
    
    if (ampm == "PM" && hour < 12) hour += 12;
    if (ampm == "AM" && hour == 12) hour = 0;
    
    return hour * 60 + minute;
  }
  
  return -1;
}

int TimeService::parseDurationToMins(String apiDuration) {
  int firstColon = apiDuration.indexOf(':');
  int secondColon = apiDuration.indexOf(':', firstColon + 1);
  if (firstColon == -1 || secondColon == -1) return -1;

  int hour = apiDuration.substring(0, firstColon).toInt();
  int minute = apiDuration.substring(firstColon + 1, secondColon).toInt();

  return hour * 60 + minute;
}

bool TimeService::isTimeInWindow(int currentMins, const String& startStr, const String& endStr) {
  int startH = startStr.substring(0, 2).toInt();
  int startM = startStr.substring(3, 5).toInt();
  int startMins = startH * 60 + startM;

  int endH = endStr.substring(0, 2).toInt();
  int endM = endStr.substring(3, 5).toInt();
  int endMins = endH * 60 + endM;

  if (startMins < endMins) return (currentMins >= startMins && currentMins < endMins);
  else return (currentMins >= startMins || currentMins < endMins);
}

int TimeService::getActiveNightAction(const Config& config) {
  if (!config.night_mode) return -1;

  struct tm timeinfo;
  if (!getLocalTime(&timeinfo)) return -1;
  int currentMins = timeinfo.tm_hour * 60 + timeinfo.tm_min;

  if (config.night_action == 3) {
    if (isTimeInWindow(currentMins, config.night_start, config.night_end)) return 2;
    if (isTimeInWindow(currentMins, config.night_dim_start, config.night_end)) return 1;
    return -1;
  }

  if (isTimeInWindow(currentMins, config.night_start, config.night_end)) {
    return config.night_action;
  }

  return -1;
}