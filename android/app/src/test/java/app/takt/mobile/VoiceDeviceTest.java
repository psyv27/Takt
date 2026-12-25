package app.takt.mobile;

import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import org.junit.Test;
import static org.junit.Assert.*;

public class VoiceDeviceTest {
    @Test public void uniqueDeviceKeysAndAccountIsolation(){
        String key=VoiceSettings.deviceKey(true,15,"local-address","Mic");
        assertNotEquals(key,VoiceSettings.deviceKey(false,15,"local-address","Mic"));
        assertFalse(key.contains("local-address"));
        String scope=VoiceSettings.scope("https://Takt.Example:443/",1);
        assertEquals(scope,VoiceSettings.scope("https://takt.example",1));
        assertNotEquals(scope,VoiceSettings.scope("https://takt.example",2));
        assertNotEquals(scope,VoiceSettings.scope("https://other.example",1));
        VoiceSettings v=new VoiceSettings();v.routes(key,"");v.put(2,175,true);
        String encoded=v.serialize();assertFalse(encoded.contains("local-address"));
        VoiceSettings loaded=VoiceSettings.parse(encoded);
        assertEquals(key,loaded.input());assertEquals("",loaded.output());
        assertEquals(175,loaded.level(2).gain);assertTrue(loaded.level(2).mute);
        assertEquals(100,loaded.level(3).effective());assertEquals(100,new VoiceSettings().level(2).effective());
        for(long i=10;i<300;i++)v.put(i,25,false);
        assertEquals(100,v.level(2).gain);assertEquals(25,VoiceSettings.parse(v.serialize()).level(299).gain);
        assertEquals(100,VoiceSettings.parse("{\"input\":\"bad\"}").level(299).gain);
        assertThrows(IllegalArgumentException.class,()->v.put(1,201,false));
    }
    @Test public void explicitRouteMustBeUniqueAvailableAndConfirmed(){
        String key=VoiceSettings.deviceKey(false,3,"a","headset");
        VoiceRoute.Device headset=new VoiceRoute.Device(key,"headset",8,true);
        List<VoiceRoute.Device> list=Collections.singletonList(headset);
        assertTrue(VoiceRoute.usable(list,""));assertTrue(VoiceRoute.usable(list,key));
        assertEquals(8,VoiceRoute.find(list,key).id);
        assertTrue(VoiceRoute.routeConfirmed(key,headset,8));assertFalse(VoiceRoute.routeConfirmed(key,headset,9));
        assertFalse(VoiceRoute.routeConfirmed(key,headset,0));assertFalse(VoiceRoute.usable(Collections.emptyList(),key));
        assertTrue(VoiceRoute.routeConfirmed("",null,0));assertTrue(VoiceRoute.microphoneChanged(8,9));
        assertTrue(VoiceRoute.microphoneChanged(8,0));assertFalse(VoiceRoute.microphoneChanged(0,8));
        VoiceRoute.Device duplicate=new VoiceRoute.Device(key,"headset",9,true);
        assertFalse(VoiceRoute.usable(VoiceRoute.disambiguate(Arrays.asList(headset,duplicate)),key));
        assertFalse(VoiceRoute.usable(Collections.singletonList(new VoiceRoute.Device(key,"headset",8,false)),key));
    }
    private static VoiceWire.Peer p(long id,long stream){return new VoiceWire.Peer(id,stream,"usr"+id,true);}
    private static byte[] frame(long id,long stream,long seq,short value){
        byte[] b=new byte[337];ByteBuffer.wrap(b).put((byte)2).putLong(id).putInt((int)stream).putInt((int)seq);
        Arrays.fill(b,17,b.length,(byte)VoiceWire.encode(value));return b;
    }
    @Test public void separateGainLocalMuteClippingAndIncarnation(){
        VoiceSettings settings=new VoiceSettings();VoiceWire.Mixer mixer=new VoiceWire.Mixer(1,settings);short[] out=new short[320];
        List<VoiceWire.Peer> peers=Arrays.asList(p(1,10),p(2,20),p(3,30),p(4,40));mixer.update(peers);
        mixer.localLevel(2,200,false);mixer.localLevel(3,50,false);mixer.localLevel(4,100,true);
        mixer.offer(frame(2,20,1,(short)1000),0);mixer.offer(frame(3,30,1,(short)1000),0);
        mixer.offer(frame(4,40,1,(short)3000),0);mixer.offer(frame(1,10,1,(short)3000),0);
        assertTrue(mixer.mix(out,1));assertEquals(988*2+988/2,out[0]);
        mixer.offer(frame(2,20,2,(short)1000),2);mixer.localLevel(2,200,true);mixer.localLevel(2,200,false);
        assertFalse(mixer.mix(out,3));
        mixer.offer(frame(2,20,3,(short)32767),4);mixer.offer(frame(3,30,2,(short)32767),4);
        assertTrue(mixer.mix(out,5));assertEquals(32767,out[0]);
        mixer.offer(frame(2,20,4,(short)1000),6);mixer.update(Arrays.asList(p(1,10),p(3,30)));assertFalse(mixer.mix(out,7));
        mixer.update(Arrays.asList(p(1,10),p(2,21),p(3,30)));
        mixer.offer(frame(2,20,5,(short)1000),8);assertFalse(mixer.mix(out,9));
        mixer.offer(frame(2,21,0,(short)1000),10);assertTrue(mixer.mix(out,11));assertEquals(1976,out[0]);
        assertTrue(settings.level(4).mute);
    }
}
