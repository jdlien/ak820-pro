#include <assert.h>
#include <stdio.h>
#define STUDIO_HOST_TEST
#include "studio_lighting.c"

static void generation(uint8_t *p,uint32_t value){
    for(unsigned i=0;i<4;i++)p[16+i]=value>>(i*8);
    uint32_t crc=checksum(p);
    for(unsigned i=0;i<4;i++)p[20+i]=crc>>(i*8);
}
int main(int argc,char **argv){
    uint8_t input[384];
    if(argc>1){
        FILE *file=fopen(argv[1],"rb");assert(file&&fread(input,1,384,file)==384);fclose(file);
        assert(acceptable(input));
        memcpy(test_banks[1],input,384);generation(test_banks[1],1);
        memcpy(test_banks[0],input,384);generation(test_banks[0],2);
        test_banks[0][48]^=1;studio_lighting_init();assert(le32(scene+16)==1);
        test_banks[0][48]^=1;
        assert(studio_lighting_reload(0));test_busy=true;
        for(int i=0;i<30;i++)studio_lighting_task();assert(loading==1&&le32(scene+16)==1);
        test_busy=false;for(int i=0;i<24;i++)studio_lighting_task();assert(!loading&&le32(scene+16)==2);
        assert(studio_stream_begin());uint8_t color[21];memset(color,17,sizeof color);
        assert(!studio_stream_chunk(80,2,color));assert(studio_stream_chunk(0,7,color));assert(!studio_stream_publish());
        for(unsigned i=7;i<81;i+=7)assert(studio_stream_chunk(i,81-i<7?81-i:7,color));
        rgb_matrix_config.mode=11;assert(studio_stream_publish());assert(studio_stream_active());
        uint8_t rgb[3];studio_lighting_pixel(10,0,rgb);assert(rgb[0]==17&&rgb[1]==17&&rgb[2]==17);
        test_now=2001;studio_lighting_task();assert(!studio_stream_active()&&rgb_matrix_config.mode==11);
        assert(studio_stream_begin());test_now=4002;studio_lighting_task();assert(!staging);
        // A press just before the 32-bit timer rolls over still advances
        // at the selected rate. A press after frame start waits one frame.
        press_n=2;
        presses[0]=(press_t){UINT32_MAX-99,49,0};
        presses[1]=(press_t){1,56,1};
        static const unsigned radii_at_100ms[]={2818,3801,4784,9503,19005};
        for (unsigned speed=0;speed<5;speed++) {
            rgb_matrix_config.speed=speed*255/4;
            studio_begin_frame(0);
            assert(ring_count==1 && rings[0].radius==radii_at_100ms[speed]);
        }
        return 0;
    }
    while(fread(input,1,384,stdin)==384){
        uint32_t now;uint8_t hits;
        assert(fread(&now,4,1,stdin)==1&&fread(&hits,1,1,stdin)==1&&hits<=16);
        accept(input);scene_start=0;rgb_matrix_config.mode=RGB_MATRIX_CUSTOM_STUDIO;
        rgb_matrix_config.speed=(input[11]-1)*255u/4u;
        press_n=hits;
        for(unsigned i=0;i<hits;i++)assert(fread(&presses[i],sizeof(press_t),1,stdin)==1);
        studio_begin_frame(now);
        for(unsigned led=0;led<81;led++){uint8_t rgb[3];studio_lighting_pixel(led,now,rgb);fwrite(rgb,1,3,stdout);}
    }
    return 0;
}
