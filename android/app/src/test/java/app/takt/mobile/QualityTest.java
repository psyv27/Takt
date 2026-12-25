package app.takt.mobile;

import org.junit.Test;
import static org.junit.Assert.*;
import java.util.*;
import java.nio.ByteBuffer;
import org.json.JSONObject;

public class QualityTest {
    private static final String TOKEN="A".repeat(43);
    @Test public void ticketsOnlyDowngradeOnExplicitOldVersionRejection() throws Exception {
        List<JSONObject> bodies=new ArrayList<>();
        Api.MediaTicket modern=Api.mediaTicket("voice",(route,body)->{
            bodies.add(body);return Api.object("ticket",TOKEN,"expiresIn",15,"version",2);
        });
        assertEquals(2,modern.version);assertEquals(2,bodies.get(0).getInt("version"));assertEquals(1,bodies.size());
        bodies.clear();
        Api.MediaTicket legacy=Api.mediaTicket("voice",(route,body)->{
            bodies.add(body);if(body.length()!=0)throw new Api.Failure(400,"invalid_request");
            return Api.object("ticket",TOKEN,"expiresIn",15);
        });
        assertEquals(1,legacy.version);assertEquals(2,bodies.size());assertEquals(0,bodies.get(1).length());
        for(int code:new int[]{401,403,404,429,503}) {
            bodies.clear();
            assertThrows(Api.Failure.class,()->Api.mediaTicket("voice",(r,b)->{bodies.add(b);throw new Api.Failure(code,"invalid_request");}));
            assertEquals(1,bodies.size());
        }
        bodies.clear();
        assertThrows(Exception.class,()->Api.mediaTicket("voice",(r,b)->{
            bodies.add(b);return Api.object("ticket",TOKEN,"expiresIn",15,"version",1);
        }));
        assertEquals(1,bodies.size());
        assertEquals("takt.voice.pcmu16.v2",VoiceSession.request("https://voice.example",1,2,TOKEN,2).header("Sec-WebSocket-Protocol"));
        assertEquals("takt.media.jpeg.v2",MediaSession.request("https://voice.example",1,2,TOKEN,2).header("Sec-WebSocket-Protocol"));
    }
    private static byte[] audio(long seq,short[] values){
        ByteBuffer b=ByteBuffer.allocate(values.length+17).put((byte)2).putLong(2).putInt(9).putInt((int)seq);
        for(short value:values)b.put((byte)VoiceWire.encode(value));
        return b.array();
    }
    @Test public void widebandPreservesHighFrequencyAndLegacyWire() {
        short[] tone=new short[640],out=new short[640];
        double square=0;
        for(int i=0;i<tone.length;i++)tone[i]=(short)(6000*Math.sin(i*2*Math.PI*6000/16000));
        assertEquals(645,VoiceWire.tx(42,tone,2).length);
        assertEquals(325,VoiceWire.tx(42,new short[320],1).length);
        VoiceWire.Mixer mix=new VoiceWire.Mixer(1,new VoiceSettings(),2);
        mix.update(Arrays.asList(new VoiceWire.Peer(1,8,"own",false),new VoiceWire.Peer(2,9,"other",true)));
        mix.offer(audio(1,tone),0);assertTrue(mix.mix(out,2));
        double dot=0,original=0;
        for(int i=0;i<out.length;i++){square+=(double)out[i]*out[i];dot+=(double)out[i]*tone[i];original+=(double)tone[i]*tone[i];}
        assertTrue(Math.sqrt(square/out.length)>4000);assertTrue(dot/Math.sqrt(square*original)>.99);
        assertThrows(IllegalArgumentException.class,()->mix.offer(audio(2,new short[320]),3));
        mix.localLevel(2,100,true);mix.offer(audio(3,tone),4);assertFalse(mix.mix(out,5));
        short[] high=new short[1920];Arrays.fill(high,(short)1234);VoiceWire.downsample(high,out);
        for(short v:out)assertEquals(1234,v);
        for(int i=0;i<high.length;i++)high[i]=(short)(6000*Math.sin(2*Math.PI*11000*i/48000));
        VoiceWire.downsample(high,out);double aliased=0;
        for(short v:out)aliased+=(double)v*v;
        assertTrue(Math.sqrt(aliased/out.length)<1000);
    }
    @Test public void qualityProfileCapsAndVersionedRoster() {
        assertTrue(VisualProfile.MOTION.allows("camera",960,540,12));
        assertFalse(VisualProfile.MOTION.allows("camera",960,540,13));
        assertFalse(VisualProfile.LEGACY.allows("camera",960,540,8));
        assertTrue(VisualProfile.SCREEN.allows("screen",1280,720,8));
        assertFalse(VisualProfile.SCREEN.allows("camera",1280,720,6));
        assertFalse(VisualProfile.SCREEN.allows("screen",1280,721,8));
        assertEquals(VisualProfile.LEGACY,VisualProfile.choose(1,2,true));
        assertEquals(VisualProfile.LEGACY,VisualProfile.choose(2,0,true));
        assertEquals(VisualProfile.SCREEN,VisualProfile.choose(2,2,true));
        int[] fit=VisualImage.fit(1280,720,1280,VisualProfile.SCREEN);
        assertArrayEquals(new int[]{1280,720},fit);
        List<String> ends=new ArrayList<>();MediaTest.Wire wire=new MediaTest.Wire();
        MediaSession s=new MediaSession(5,6,1,new MediaSession.Events(){public void changed(){}public void ended(String reason){ends.add(reason);}},wire,2);
        try{
            s.connect("https://voice.example",TOKEN);
            wire.event(MediaTest.ready("[]").replace("\"version\":1","\"version\":2").replace("jpeg1","jpeg2"));
            assertTrue(s.ready());
            final long[] id={0};s.start("screen",1280,720,8,VisualProfile.SCREEN,new MediaSession.Start(){
                public void ready(MediaSession.Stream st){id[0]=st.id;}public void failed(String why){fail(why);}
            });
            assertTrue(wire.controls.get(0).contains("\"profile\":\"screen\""));
            wire.event("{\"type\":\"started\",\"streamId\":12,\"kind\":\"screen\",\"width\":1280,\"height\":720,\"fps\":8,\"profile\":\"screen\"}");
            assertEquals(12,id[0]);assertEquals(VisualProfile.SCREEN,s.own().profile);
            assertFalse(s.frame(12,new byte[98305]));
            s.stop();assertNull(s.own());
        }finally{s.close("left");}
    }
}
