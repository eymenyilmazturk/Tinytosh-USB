#include "PcMonitorService.h"

#include <ArduinoJson.h>

#include "JsonSerializer.h"
#include "LogService.h"
#include "UsbLink.h"

PcMonitorService::PcMonitorService(CommandCallback onCommand) : onCommandCb(onCommand) {}

bool PcMonitorService::handleMessages(AppState &state) {
    bool configUpdated = false;
    String message;

    while (UsbLink::nextMessage(message)) {
        if (message == "GET_UPDATE") {
            UsbLink::send("SYS_UPDATE:" + JsonSerializer::buildAppStateJson(state));
        } else if (message.startsWith("SAVE_CFG:")) {
            bool ok = JsonSerializer::parseConfig(message.c_str() + 9, state);
            UsbLink::send(ok ? "SAVE_OK" : "SAVE_ERR");
            if (ok) configUpdated = true;
        } else if (message.startsWith("CMD:")) {
            onCommandCb(message.substring(4));
        } else if (message.startsWith("MIRROR:") || message.startsWith("PREVIEW:") || message.startsWith("DRAFT:")) {
            onCommandCb(message);
        } else if (message.startsWith("{")) {
            parseStats(message, state);
        }
    }

    if (millis() - state.pc.last_update > DATA_TIMEOUT_MS) {
        state.pc.cpu_percent = 0;
        state.pc.net_down_kb = 0;
        state.pc.mem_percent = 0;
        state.pc.disk_percent = 0;
    }

    if (millis() - state.media.last_update > DATA_TIMEOUT_MS) {
        state.media.status = "stopped";
        state.media.name = "";
        state.media.author = "";
        state.media.album = "";
        state.media.video = false;
        state.audio_playing = false;
        state.game = PcGame();
    }

    return configUpdated;
}

void PcMonitorService::parseStats(const String& json, AppState &state) {
    DynamicJsonDocument doc(1024); 
    DeserializationError error = deserializeJson(doc, json);

    if (!error) {
        state.pc.cpu_percent = doc["cpu_percent"] | 0.0;
        state.pc.mem_percent = doc["mem_percent"] | 0.0;
        state.pc.disk_percent = doc["disk_percent"] | 0.0;
        state.pc.net_down_kb = doc["net_down_kb"] | 0.0;
        
        state.media.status = doc["media_status"] | "stopped";
        state.media.name = doc["media_name"] | "";
        state.media.author = doc["media_author"] | "";
        state.media.album = doc["media_album"] | "";
        
        state.audio_playing = doc["audio_playing"] | false;
        state.media.video = doc["media_video"] | false;
        state.media.position_sec = doc["media_position"] | 0;
        state.media.length_sec = doc["media_length"] | 0;

        state.game.name = doc["game"] | "";
        state.game.active = state.game.name.length() > 0;
        state.game.fps = doc["fps"] | 0;
        state.game.gpu_percent = doc["gpu_percent"] | -1;
        state.game.gpu_temp = doc["gpu_temp"] | 0;
        
        String incoming_id = doc["pc_id"] | "";
        if (incoming_id != "") {
            state.config.active_pc_id = incoming_id;
        }
        
        unsigned long current_time = millis();
        state.pc.last_update = current_time; 
        state.media.last_update = current_time;
    }
}
