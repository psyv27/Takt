package app.takt.mobile;

/** Server-advertised limits; legacy streams remain visible to v1 participants. */
enum VisualProfile {
    LEGACY("legacy",960,518400,5,49152,81920),
    MOTION("motion",960,518400,12,65536,163840),
    SCREEN("screen",1280,921600,8,98304,163840);
    final String wire;final int side,area,fps,bytes,bytesPerSecond;
    VisualProfile(String wire,int side,int area,int fps,int bytes,int rate){
        this.wire=wire;this.side=side;this.area=area;this.fps=fps;this.bytes=bytes;bytesPerSecond=rate;
    }
    boolean dimensions(int w,int h){return w>0&&h>0&&w<=side&&h<=side&&(long)w*h<=area;}
    boolean allows(String kind,int w,int h,int rate){
        return ("camera".equals(kind)||"screen".equals(kind))&&(this!=SCREEN||"screen".equals(kind))&&
                dimensions(w,h)&&rate>=1&&rate<=fps;
    }
    static VisualProfile parse(String wire){
        for(VisualProfile p:values())if(p.wire.equals(wire))return p;
        throw new IllegalArgumentException("profile");
    }
    static VisualProfile choose(int version,int choice,boolean screen){
        if(version!=2||choice==0)return LEGACY;
        return screen&&choice==2?SCREEN:MOTION;
    }
    static int side(int choice,VisualProfile profile){
        return profile==SCREEN?1280:choice==0?640:choice==1?640:960;
    }
    static int rate(int choice,VisualProfile profile){
        return profile==LEGACY?3:profile==SCREEN?6:choice==1?8:10;
    }
}
