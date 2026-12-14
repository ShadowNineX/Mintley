#include <stdbool.h>
#include <FastEPD.h>

// X-only transport. FastEPD owns the LCD handle and its DMA completion ISR.
// Keep the row strobes here so Rust never accesses the volatile ISR flag
// or starts another gate scan while the previous row is still in flight.
int IRAM_ATTR mintleyXWait(void) {
    for (unsigned us = 0; !dma_is_done; ++us) {
        if (us >= 10000) return ESP_ERR_TIMEOUT;
        delayMicroseconds(1);
    }
    return ESP_OK;
}

void IRAM_ATTR mintleyXStart(FASTEPDSTATE *state) {
    bbepRowControl(state, ROW_START);
}

int IRAM_ATTR mintleyXRow(FASTEPDSTATE *state, const uint8_t *row, size_t bytes, bool step) {
    int result = mintleyXWait();
    if (result != ESP_OK) return result;
    if (step) bbepRowControl(state, ROW_STEP);
    result = gpio_set_level((gpio_num_t)state->panelDef.ioCKV, 1);
    if (result != ESP_OK) return result;
    dma_is_done = false;
    result = esp_lcd_panel_io_tx_color(io_handle, -1, row, bytes);
    if (result != ESP_OK) dma_is_done = true;
    return result;
}
