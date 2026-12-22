#ifndef USB_LINK_H
#define USB_LINK_H

#include <Arduino.h>

#include "HttpService.h"

// Line based link to the Tinytosh PC app over the ESP32-C3 USB port.
//
// Device -> PC:  PONG:<protocol>:<device id>:<firmware version>     answer to PING
//                HTTP_REQ:<json>                 "fetch this URL for me"
//                TIME_REQ                        "send me the current time"
//                SYS_UPDATE:<json>               answer to GET_UPDATE
//                SAVE_OK / SAVE_ERR              answer to SAVE_CFG
//                SCREEN:<id>                     the screen being shown
//                FRAME:<base64>                  what the OLED shows, while MIRROR is on
//                PREVIEW:<id>:<base64>           answer to PREVIEW
//                VIZ_ON:<bands>:<sensitivity>:<smoothing>:<auto gain> / VIZ_OFF
//                anything else                   log line
// PC -> Device:  PING
//                TIME:<epoch>:<utc offset in minutes>
//                HTTP_RES:<id>:<code>:<body length>:<body>
//                MIRROR:<0|1>, PREVIEW:<id>, DRAFT:<json, unsaved settings for PREVIEW>, VIZ:<levels, see VisualizerService.h>
//                GET_UPDATE, SAVE_CFG:<json>, CMD:<name>, {pc stats json}
//
// A single task reads the port, so requests may be made from any other task.
class UsbLink {
public:
    static const int PROTOCOL_VERSION = 3;
    // Shown in the app, which offers to install the firmware it carries when this is older
    static constexpr const char* FIRMWARE_VERSION = "3.3.0";

    static void begin();
    static String deviceId();
    static bool isConnected();

    static void send(const String& line);
    static void sendLog(const String& line);
    // Drops the picture and returns false if the port is too busy to take it at once
    static bool sendPicture(const String& prefix, const uint8_t* buffer, size_t size);
    static bool nextMessage(String& message);

    // Returns false if the PC did not answer. code is the HTTP status, or 0 if the PC could not
    // reach the server, in which case body holds the reason.
    static bool httpRequest(const HttpRequest& request, int& code, String& body);

    static bool waitForTime(unsigned long timeoutMs);
    static int utcOffsetMin();

private:
    static constexpr const char* TAG = "UsbLink";

    static const size_t RX_BUFFER_SIZE = 32768;
    static const size_t TX_BUFFER_SIZE = 8192;
    static const size_t MAX_LINE_CHARS = 30000;
    static const size_t MAX_QUEUED_STATS = 4;
    static const size_t MAX_QUEUED_MESSAGES = 16;
    static const unsigned long LINK_TIMEOUT_MS = 5000;
    static const unsigned long RESPONSE_GRACE_MS = 3000;
    static const time_t MIN_VALID_EPOCH = 1672531200;

    static void readerTask(void* parameter);
    static void handleLine(String& line);
    static void handleTime(const String& line);
    static void handleHttpResponse(const String& line);
};

#endif
