#pragma once
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
typedef struct {uint8_t h,s,v;} hsv_t;
typedef struct {uint8_t enable,mode,speed;hsv_t hsv;} rgb_config_t;
enum {RGB_MATRIX_CUSTOM_VIVID_RAINBOW_RIPPLES=11,RGB_MATRIX_CUSTOM_STUDIO=12,ME_DOM_RGB=1};
static rgb_config_t rgb_matrix_config={1,11,127,{0,255,255}};
static uint32_t test_now;
static bool test_busy;
static uint8_t test_banks[2][384];
static inline uint32_t timer_read32(void){return test_now;}
static inline uint32_t timer_elapsed32(uint32_t at){return test_now-at;}
static inline void lcd_flash_init(void){}
static inline bool anim_active(void){return false;}
static inline bool lcd_blit_busy(void){return test_busy;}
static inline bool flash_busy(void){return false;}
bool flash_channel_reserve(void){return !test_busy;}
static inline void flash_read_bytes(uint32_t at,uint8_t *out,uint32_t n){
    uint32_t relative=at-0xD10000;
    memcpy(out,test_banks[relative/4096]+relative%4096,n);
}
static inline void menu_edit_external(int domain){(void)domain;}
static inline bool env_store_failed(void){return false;}
static inline void eeconfig_read_rgb_matrix(rgb_config_t *out){*out=rgb_matrix_config;}
static inline bool rgb_matrix_is_enabled(void){return rgb_matrix_config.enable;}
static inline uint8_t rgb_matrix_get_mode(void){return rgb_matrix_config.mode;}
static inline uint8_t rgb_matrix_get_hue(void){return rgb_matrix_config.hsv.h;}
static inline uint8_t rgb_matrix_get_sat(void){return rgb_matrix_config.hsv.s;}
static inline uint8_t rgb_matrix_get_val(void){return rgb_matrix_config.hsv.v;}
static inline uint8_t rgb_matrix_get_speed(void){return rgb_matrix_config.speed;}
static inline void rgb_matrix_enable_noeeprom(void){rgb_matrix_config.enable=1;}
static inline void rgb_matrix_disable_noeeprom(void){rgb_matrix_config.enable=0;}
static inline void rgb_matrix_mode_noeeprom(uint8_t mode){rgb_matrix_config.mode=mode;}
static inline void rgb_matrix_mode(uint8_t mode){rgb_matrix_mode_noeeprom(mode);}
static inline void rgb_matrix_set_speed_noeeprom(uint8_t speed){rgb_matrix_config.speed=speed;}
static inline void rgb_matrix_sethsv_noeeprom(uint8_t h,uint8_t s,uint8_t v){rgb_matrix_config.hsv=(hsv_t){h,s,v};}
