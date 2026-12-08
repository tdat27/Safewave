/**
 * @file csi_collector.c
 * @brief CSI data collection and ADR-018 binary frame serialization.
 *
 * Registers the ESP-IDF WiFi CSI callback and serializes incoming CSI data
 * into the ADR-018 binary frame format for UDP transmission.
 *
 * ADR-029 extensions:
 *   - Channel-hop table for multi-band sensing (channels 1/6/11 by default)
 *   - Timer-driven channel hopping at configurable dwell intervals
 *   - NDP frame injection stub for sensing-first TX
 */

#include "csi_collector.h"
#include "stream_sender.h"
#include "edge_processing.h"

#include <string.h>
#include "esp_log.h"
#include "esp_wifi.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "sdkconfig.h"

static const char *TAG = "csi_collector";

static uint32_t s_sequence = 0;
static uint32_t s_cb_count = 0;
static uint32_t s_send_ok = 0;
static uint32_t s_send_fail = 0;
static uint32_t s_rate_skip = 0;
static uint32_t s_bssid_skip = 0;
static uint32_t s_len_skip = 0;

/* AP BSSID lock + subcarrier length lock to eliminate promiscuous neighbor noise & 64/128/192 flipping. */
static uint8_t  s_ap_bssid[6] = {0};
static bool     s_ap_bssid_valid = false;
static int64_t  s_last_bssid_rx_us = 0;
static uint16_t s_locked_iq_len = 0;
static int64_t  s_last_locked_len_us = 0;
static uint16_t s_cand_a_len = 0;
static uint8_t  s_cand_a_hits = 0;
static uint16_t s_cand_b_len = 0;
static uint8_t  s_cand_b_hits = 0;
#ifdef CONFIG_CSI_NODE_ID
static uint8_t s_node_id = CONFIG_CSI_NODE_ID;
#else
static uint8_t s_node_id = 0;
#endif

/**
 * Minimum interval between UDP sends in microseconds.
 * Default: 70 ms (~14 Hz) when running single-node.
 */
#define CSI_MIN_SEND_INTERVAL_US  (70 * 1000)
static int64_t s_last_send_us = 0;

/**
 * TDM uses the AP's TSF clock so associated stations share slot boundaries.
 * 25 ms/slot across 3 nodes = 75 ms cycle (~13.3 Hz per node) with 2 ms guard.
 */
#define CSI_TDM_SLOT_WIDTH_US  (25 * 1000)
#define CSI_TDM_GUARD_US       (2 * 1000)
static uint8_t s_tdm_slot_index = 0;
static uint8_t s_tdm_node_count = 1;
static bool s_tdm_sync_warned = false;
static portMUX_TYPE s_tdm_frame_mux = portMUX_INITIALIZER_UNLOCKED;
static uint8_t s_tdm_pending_frame[CSI_MAX_FRAME_SIZE];
static size_t s_tdm_pending_len = 0;
static uint32_t s_tdm_pending_generation = 0;

/* ---- ADR-029: Channel-hop state ---- */

/** Channel hop table (populated from NVS at boot or via set_hop_table). */
static uint8_t  s_hop_channels[CSI_HOP_CHANNELS_MAX] = {1, 6, 11, 36, 40, 44};

/** Number of active channels in the hop table. 1 = single-channel (no hop). */
static uint8_t  s_hop_count   = 1;

/** Dwell time per channel in milliseconds. */
static uint32_t s_dwell_ms    = 50;

/** Current index into s_hop_channels. */
static uint8_t  s_hop_index   = 0;

/** Handle for the periodic hop timer. NULL when timer is not running. */
static esp_timer_handle_t s_hop_timer = NULL;

static void csi_tdm_sender_task(void *arg)
{
    (void)arg;
    uint8_t frame_buf[CSI_MAX_FRAME_SIZE];
    uint32_t last_sent_generation = 0;
    uint64_t last_cycle = UINT64_MAX;
    uint64_t slot_width_us = CSI_TDM_SLOT_WIDTH_US;
    uint64_t cycle_us = slot_width_us * s_tdm_node_count;
    uint64_t slot_start_us =
        (uint64_t)s_tdm_slot_index * slot_width_us + CSI_TDM_GUARD_US;
    uint64_t slot_end_us =
        ((uint64_t)s_tdm_slot_index + 1) * slot_width_us - CSI_TDM_GUARD_US;

    while (true) {
        int64_t tsf_us = esp_wifi_get_tsf_time(WIFI_IF_STA);
        if (tsf_us <= 0) {
            if (!s_tdm_sync_warned) {
                ESP_LOGW(TAG, "Waiting for WiFi TSF sync; TDM sends paused");
                s_tdm_sync_warned = true;
            }
        } else {
            uint64_t tsf = (uint64_t)tsf_us;
            uint64_t cycle = tsf / cycle_us;
            uint64_t phase_us = tsf % cycle_us;

            if (cycle != last_cycle &&
                phase_us >= slot_start_us && phase_us < slot_end_us) {
                size_t frame_len = 0;
                uint32_t frame_generation = 0;

                portENTER_CRITICAL(&s_tdm_frame_mux);
                if (s_tdm_pending_generation != last_sent_generation) {
                    frame_len = s_tdm_pending_len;
                    frame_generation = s_tdm_pending_generation;
                    if (frame_len > 0) {
                        memcpy(frame_buf, s_tdm_pending_frame, frame_len);
                    }
                }
                portEXIT_CRITICAL(&s_tdm_frame_mux);

                last_cycle = cycle;
                if (frame_len > 0) {
                    int ret = stream_sender_send(frame_buf, frame_len);
                    if (ret > 0) {
                        s_send_ok++;
                        last_sent_generation = frame_generation;
                    } else {
                        s_send_fail++;
                        if (s_send_fail <= 5) {
                            ESP_LOGW(TAG, "sendto failed (fail #%lu)",
                                     (unsigned long)s_send_fail);
                        }
                    }
                }
            }
        }

        TickType_t tdm_ticks = pdMS_TO_TICKS(10);
        vTaskDelay(tdm_ticks > 0 ? tdm_ticks : 1);
    }
}

/**
 * Serialize CSI data into ADR-018 binary frame format.
 *
 * Layout:
 *   [0..3]   Magic: 0xC5110001 (LE)
 *   [4]      Node ID
 *   [5]      Number of antennas (rx_ctrl.rx_ant + 1 if available, else 1)
 *   [6..7]   Number of subcarriers (LE u16) = len / (2 * n_antennas)
 *   [8..11]  Frequency MHz (LE u32) — derived from channel
 *   [12..15] Sequence number (LE u32)
 *   [16]     RSSI (i8)
 *   [17]     Noise floor (i8)
 *   [18..19] Reserved
 *   [20..]   I/Q data (raw bytes from ESP-IDF callback)
 */
size_t csi_serialize_frame(const wifi_csi_info_t *info, uint8_t *buf, size_t buf_len)
{
    if (info == NULL || buf == NULL || info->buf == NULL) {
        return 0;
    }

    uint8_t n_antennas = 1;  /* ESP32-S3 typically reports 1 antenna for CSI */
    uint16_t iq_len = (uint16_t)info->len;
    uint16_t n_subcarriers = iq_len / (2 * n_antennas);

    size_t frame_size = CSI_HEADER_SIZE + iq_len;
    if (frame_size > buf_len) {
        ESP_LOGW(TAG, "Buffer too small: need %u, have %u", (unsigned)frame_size, (unsigned)buf_len);
        return 0;
    }

    /* Derive frequency from channel number */
    uint8_t channel = info->rx_ctrl.channel;
    uint32_t freq_mhz;
    if (channel >= 1 && channel <= 13) {
        freq_mhz = 2412 + (channel - 1) * 5;
    } else if (channel == 14) {
        freq_mhz = 2484;
    } else if (channel >= 36 && channel <= 177) {
        freq_mhz = 5000 + channel * 5;
    } else {
        freq_mhz = 0;
    }

    /* Magic (LE) */
    uint32_t magic = CSI_MAGIC;
    memcpy(&buf[0], &magic, 4);

    /* Node ID */
    buf[4] = s_node_id;

    /* Number of antennas */
    buf[5] = n_antennas;

    /* Number of subcarriers (LE u16) */
    memcpy(&buf[6], &n_subcarriers, 2);

    /* Frequency MHz (LE u32) */
    memcpy(&buf[8], &freq_mhz, 4);

    /* Sequence number (LE u32) */
    uint32_t seq = s_sequence++;
    memcpy(&buf[12], &seq, 4);

    /* RSSI (i8) */
    buf[16] = (uint8_t)(int8_t)info->rx_ctrl.rssi;

    /* Noise floor (i8) */
    buf[17] = (uint8_t)(int8_t)info->rx_ctrl.noise_floor;

    /* Reserved */
    buf[18] = 0;
    buf[19] = 0;

    /* I/Q data (zero corrupted first 4 bytes if hardware flags first_word_invalid) */
    memcpy(&buf[CSI_HEADER_SIZE], info->buf, iq_len);
    if (info->first_word_invalid && iq_len >= 4) {
        memset(&buf[CSI_HEADER_SIZE], 0, 4);
    }

    return frame_size;
}

/**
 * WiFi CSI callback — invoked by ESP-IDF when CSI data is available.
 */
static void wifi_csi_callback(void *ctx, wifi_csi_info_t *info)
{
    (void)ctx;
    if (info == NULL || info->buf == NULL || info->len <= 0) {
        return;
    }
    s_cb_count++;
    int64_t now_us = esp_timer_get_time();

    /* 1. Filter out unrelated neighbor routers/phones when connected AP BSSID is active. */
    if (!s_ap_bssid_valid && (s_cb_count % 50) == 1) {
        wifi_ap_record_t ap_info;
        if (esp_wifi_sta_get_ap_info(&ap_info) == ESP_OK) {
            memcpy(s_ap_bssid, ap_info.bssid, 6);
            s_ap_bssid_valid = true;
            ESP_LOGI(TAG, "Locked CSI AP BSSID %02x:%02x:%02x:%02x:%02x:%02x",
                     s_ap_bssid[0], s_ap_bssid[1], s_ap_bssid[2],
                     s_ap_bssid[3], s_ap_bssid[4], s_ap_bssid[5]);
        }
    }
    if (s_ap_bssid_valid) {
        bool from_ap = (memcmp(info->mac, s_ap_bssid, 6) == 0);
        if (from_ap) {
            s_last_bssid_rx_us = now_us;
        } else if (s_last_bssid_rx_us > 0 && (now_us - s_last_bssid_rx_us) < 1500000LL) {
            s_bssid_skip++;
            return;
        }
    }

    /* 2. Lock onto consistent standard CSI length (<= 256 bytes = <= 128 subcarriers) so frames
     *    never flip 64 <-> 128 <-> 192 subcarriers mid-session. */
    uint16_t iq_len = (uint16_t)info->len;
    if (iq_len > (EDGE_MAX_SUBCARRIERS * 2)) {
        s_len_skip++;
        return;
    }
    if (s_locked_iq_len != 0) {
        if (iq_len == s_locked_iq_len) {
            s_last_locked_len_us = now_us;
        } else if ((now_us - s_last_locked_len_us) < 3000000LL) {
            s_len_skip++;
            return;
        } else {
            /* Locked stream stalled > 3s -> unlock to adapt cleanly. */
            s_locked_iq_len = 0;
            s_cand_a_len = 0;
            s_cand_a_hits = 0;
            s_cand_b_len = 0;
            s_cand_b_hits = 0;
        }
    }
    if (s_locked_iq_len == 0) {
        if (s_cand_a_len == 0 || s_cand_a_len == iq_len) {
            s_cand_a_len = iq_len;
            if (++s_cand_a_hits >= 6) {
                s_locked_iq_len = iq_len;
                s_last_locked_len_us = now_us;
                ESP_LOGI(TAG, "Locked CSI iq_len=%u (%u subcarriers)",
                         (unsigned)iq_len, (unsigned)(iq_len / 2));
            }
        } else if (s_cand_b_len == 0 || s_cand_b_len == iq_len) {
            s_cand_b_len = iq_len;
            if (++s_cand_b_hits >= 6) {
                s_locked_iq_len = iq_len;
                s_last_locked_len_us = now_us;
                ESP_LOGI(TAG, "Locked CSI iq_len=%u (%u subcarriers)",
                         (unsigned)iq_len, (unsigned)(iq_len / 2));
            }
        }
    }

    if (s_cb_count <= 3 || (s_cb_count % 200) == 0) {
        ESP_LOGI(TAG, "CSI cb #%lu: len=%d rssi=%d ch=%d bssid_skip=%lu len_skip=%lu",
                 (unsigned long)s_cb_count, info->len,
                 info->rx_ctrl.rssi, info->rx_ctrl.channel,
                 (unsigned long)s_bssid_skip, (unsigned long)s_len_skip);
    }

    uint8_t frame_buf[CSI_MAX_FRAME_SIZE];
    size_t frame_len = csi_serialize_frame(info, frame_buf, sizeof(frame_buf));

    if (frame_len > 0) {
        /* Rate-limit UDP sends to avoid ENOMEM from lwIP pbuf exhaustion.
         * In promiscuous mode, CSI callbacks can fire 100-500+ times/sec.
         * The sensing pipeline samples at 10 Hz. */
        if (s_tdm_node_count > 1) {
            portENTER_CRITICAL(&s_tdm_frame_mux);
            memcpy(s_tdm_pending_frame, frame_buf, frame_len);
            s_tdm_pending_len = frame_len;
            s_tdm_pending_generation++;
            portEXIT_CRITICAL(&s_tdm_frame_mux);
        } else if ((esp_timer_get_time() - s_last_send_us) >= CSI_MIN_SEND_INTERVAL_US) {
            /* Rate-limit failed attempts too, not only successful sends. */
            s_last_send_us = esp_timer_get_time();
            int ret = stream_sender_send(frame_buf, frame_len);
            if (ret > 0) {
                s_send_ok++;
            } else {
                s_send_fail++;
                if (s_send_fail <= 5) {
                    ESP_LOGW(TAG, "sendto failed (fail #%lu)", (unsigned long)s_send_fail);
                }
            }
        } else {
            s_rate_skip++;
        }
    }

    if ((s_cb_count % 1000) == 0) {
        ESP_LOGI(TAG, "UDP stats: sent=%lu failed=%lu rate_skipped=%lu",
                 (unsigned long)s_send_ok, (unsigned long)s_send_fail,
                 (unsigned long)s_rate_skip);
    }

    /* ADR-039: Enqueue raw I/Q into edge processing ring buffer. */
    if (info->buf && info->len > 0) {
        edge_enqueue_csi((const uint8_t *)info->buf, (uint16_t)info->len,
                         (int8_t)info->rx_ctrl.rssi, info->rx_ctrl.channel);
    }
}

/**
 * Promiscuous mode callback — required for CSI to fire on all received frames.
 * We don't need the packet content, just the CSI triggered by reception.
 */
static void wifi_promiscuous_cb(void *buf, wifi_promiscuous_pkt_type_t type)
{
    /* No-op: CSI callback is registered separately and fires in parallel. */
    (void)buf;
    (void)type;
}

esp_err_t csi_collector_init(uint8_t node_id, uint8_t tdm_slot_index,
                             uint8_t tdm_node_count)
{
    s_node_id = node_id;
    if (tdm_node_count == 0 || tdm_slot_index >= tdm_node_count) {
        ESP_LOGE(TAG, "Invalid TDM config: slot=%u nodes=%u",
                 (unsigned)tdm_slot_index, (unsigned)tdm_node_count);
        return ESP_ERR_INVALID_ARG;
    }
    s_tdm_slot_index = tdm_slot_index;
    s_tdm_node_count = tdm_node_count;

    if (s_tdm_node_count > 1) {
        if (xTaskCreate(csi_tdm_sender_task, "csi_tdm_tx", 4096, NULL, 5, NULL)
            != pdPASS) {
            ESP_LOGE(TAG, "Failed to create TDM sender task");
            return ESP_ERR_NO_MEM;
        }
    }

    /* Enable promiscuous mode — required for reliable CSI callbacks.
     * Without this, CSI only fires on frames destined to this station,
     * which may be very infrequent on a quiet network. */
    ESP_ERROR_CHECK(esp_wifi_set_promiscuous(true));
    ESP_ERROR_CHECK(esp_wifi_set_promiscuous_rx_cb(wifi_promiscuous_cb));

    wifi_promiscuous_filter_t filt = {
        .filter_mask = WIFI_PROMIS_FILTER_MASK_MGMT | WIFI_PROMIS_FILTER_MASK_DATA,
    };
    ESP_ERROR_CHECK(esp_wifi_set_promiscuous_filter(&filt));

    ESP_LOGI(TAG, "Promiscuous mode enabled for CSI capture");

    /* Use LLTF only so Legacy/HT20/HT40/STBC router frames all yield uniform 64 subcarriers. */
    wifi_csi_config_t csi_config = {
        .lltf_en = true,
        .htltf_en = false,
        .stbc_htltf2_en = false,
        .ltf_merge_en = false,
        .channel_filter_en = false,
        .manu_scale = false,
        .shift = false,
    };

    ESP_ERROR_CHECK(esp_wifi_set_csi_config(&csi_config));
    ESP_ERROR_CHECK(esp_wifi_set_csi_rx_cb(wifi_csi_callback, NULL));
    ESP_ERROR_CHECK(esp_wifi_set_csi(true));

    wifi_ap_record_t ap_info;
    if (esp_wifi_sta_get_ap_info(&ap_info) == ESP_OK) {
        memcpy(s_ap_bssid, ap_info.bssid, 6);
        s_ap_bssid_valid = true;
        ESP_LOGI(TAG, "Locked CSI AP BSSID %02x:%02x:%02x:%02x:%02x:%02x (ch=%u)",
                 s_ap_bssid[0], s_ap_bssid[1], s_ap_bssid[2],
                 s_ap_bssid[3], s_ap_bssid[4], s_ap_bssid[5],
                 (unsigned)ap_info.primary);
    }

    ESP_LOGI(TAG, "CSI collection initialized (node_id=%d, channel=%d, TDM slot=%u/%u)",
             s_node_id, CONFIG_CSI_WIFI_CHANNEL,
             (unsigned)s_tdm_slot_index, (unsigned)s_tdm_node_count);
    return ESP_OK;
}

/* ---- ADR-029: Channel hopping ---- */

void csi_collector_set_hop_table(const uint8_t *channels, uint8_t hop_count, uint32_t dwell_ms)
{
    if (channels == NULL) {
        ESP_LOGW(TAG, "csi_collector_set_hop_table: channels is NULL");
        return;
    }
    if (hop_count == 0 || hop_count > CSI_HOP_CHANNELS_MAX) {
        ESP_LOGW(TAG, "csi_collector_set_hop_table: invalid hop_count=%u (max=%u)",
                 (unsigned)hop_count, (unsigned)CSI_HOP_CHANNELS_MAX);
        return;
    }
    if (dwell_ms < 10) {
        ESP_LOGW(TAG, "csi_collector_set_hop_table: dwell_ms=%lu too small, clamping to 10",
                 (unsigned long)dwell_ms);
        dwell_ms = 10;
    }

    memcpy(s_hop_channels, channels, hop_count);
    s_hop_count = hop_count;
    s_dwell_ms  = dwell_ms;
    s_hop_index = 0;

    ESP_LOGI(TAG, "Hop table set: %u channels, dwell=%lu ms", (unsigned)hop_count,
             (unsigned long)dwell_ms);
    for (uint8_t i = 0; i < hop_count; i++) {
        ESP_LOGI(TAG, "  hop[%u] = channel %u", (unsigned)i, (unsigned)channels[i]);
    }
}

void csi_hop_next_channel(void)
{
    if (s_hop_count <= 1) {
        /* Single-channel mode: no-op for backward compatibility. */
        return;
    }

    s_hop_index = (s_hop_index + 1) % s_hop_count;
    uint8_t channel = s_hop_channels[s_hop_index];

    /*
     * esp_wifi_set_channel() changes the primary channel.
     * The second parameter is the secondary channel offset for HT40;
     * we use HT20 (no secondary) for sensing.
     */
    esp_err_t err = esp_wifi_set_channel(channel, WIFI_SECOND_CHAN_NONE);
    if (err != ESP_OK) {
        ESP_LOGW(TAG, "Channel hop to %u failed: %s", (unsigned)channel, esp_err_to_name(err));
    } else if ((s_cb_count % 200) == 0) {
        /* Periodic log to confirm hopping is working (not every hop). */
        ESP_LOGI(TAG, "Hopped to channel %u (index %u/%u)",
                 (unsigned)channel, (unsigned)s_hop_index, (unsigned)s_hop_count);
    }
}

/**
 * Timer callback for channel hopping.
 * Called every s_dwell_ms milliseconds from the esp_timer context.
 */
static void hop_timer_cb(void *arg)
{
    (void)arg;
    csi_hop_next_channel();
}

void csi_collector_start_hop_timer(void)
{
    if (s_hop_count <= 1) {
        ESP_LOGI(TAG, "Single-channel mode: hop timer not started");
        return;
    }

    if (s_hop_timer != NULL) {
        ESP_LOGW(TAG, "Hop timer already running");
        return;
    }

    esp_timer_create_args_t timer_args = {
        .callback = hop_timer_cb,
        .arg      = NULL,
        .name     = "csi_hop",
    };

    esp_err_t err = esp_timer_create(&timer_args, &s_hop_timer);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "Failed to create hop timer: %s", esp_err_to_name(err));
        return;
    }

    uint64_t period_us = (uint64_t)s_dwell_ms * 1000;
    err = esp_timer_start_periodic(s_hop_timer, period_us);
    if (err != ESP_OK) {
        ESP_LOGE(TAG, "Failed to start hop timer: %s", esp_err_to_name(err));
        esp_timer_delete(s_hop_timer);
        s_hop_timer = NULL;
        return;
    }

    ESP_LOGI(TAG, "Hop timer started: period=%lu ms, channels=%u",
             (unsigned long)s_dwell_ms, (unsigned)s_hop_count);
}

/* ---- ADR-029: NDP frame injection stub ---- */

esp_err_t csi_inject_ndp_frame(void)
{
    /*
     * TODO: Construct a proper 802.11 Null Data Packet frame.
     *
     * A real NDP is preamble-only (~24 us airtime, no payload) and is the
     * sensing-first TX mechanism described in ADR-029. For now we send a
     * minimal null-data frame as a placeholder so the API is wired up.
     *
     * Frame structure (IEEE 802.11 Null Data):
     *   FC (2) | Duration (2) | Addr1 (6) | Addr2 (6) | Addr3 (6) | SeqCtl (2)
     *   = 24 bytes total, no body, no FCS (hardware appends FCS).
     */
    uint8_t ndp_frame[24];
    memset(ndp_frame, 0, sizeof(ndp_frame));

    /* Frame Control: Type=Data (0x02), Subtype=Null (0x04) -> 0x0048 */
    ndp_frame[0] = 0x48;
    ndp_frame[1] = 0x00;

    /* Duration: 0 (let hardware fill) */

    /* Addr1 (destination): broadcast */
    memset(&ndp_frame[4], 0xFF, 6);

    /* Addr2 (source): will be overwritten by hardware with own MAC */

    /* Addr3 (BSSID): broadcast */
    memset(&ndp_frame[16], 0xFF, 6);

    esp_err_t err = esp_wifi_80211_tx(WIFI_IF_STA, ndp_frame, sizeof(ndp_frame), false);
    if (err != ESP_OK) {
        ESP_LOGW(TAG, "NDP inject failed: %s", esp_err_to_name(err));
    }

    return err;
}
