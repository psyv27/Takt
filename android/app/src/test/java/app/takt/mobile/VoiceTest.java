package app.takt.mobile;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import okhttp3.Request;
import okhttp3.WebSocket;
import okhttp3.WebSocketListener;
import okio.ByteString;
import org.json.JSONObject;
import org.junit.Test;
import static org.junit.Assert.*;

public class VoiceTest {
    @Test public void standardVectorsAndWireOrder() {
        int[] samples={0,-1,32767,-32768,1000,-1000};
        int[] codes={255,127,128,0,206,78};
        for(int i=0;i<samples.length;i++) assertEquals(codes[i],VoiceWire.encode((short)samples[i]));
        assertEquals(32124,VoiceWire.decode((byte)128));assertEquals(-32124,VoiceWire.decode((byte)0));
        assertEquals(0,VoiceWire.decode((byte)127));assertEquals(0,VoiceWire.decode((byte)255));
        byte[] packet=VoiceWire.tx(0x81234567L,new short[320]);
        assertEquals(325,packet.length);assertArrayEquals(new byte[]{1,(byte)0x81,0x23,0x45,0x67},Arrays.copyOf(packet,5));
        assertEquals((byte)255,packet[324]);
    }
    private static VoiceWire.Peer p(long id,long stream,boolean mic){return new VoiceWire.Peer(id,stream,"usr"+id,mic);}
    private static byte[] frame(long user,long stream,long seq,int code){
        byte[] b=new byte[337];ByteBuffer.wrap(b).put((byte)2).putLong(user).putInt((int)stream).putInt((int)seq);
        Arrays.fill(b,17,b.length,(byte)code);return b;
    }
    @Test public void jitterBoundsClampsAndIgnoresStaleSources(){
        VoiceWire.Mixer m=new VoiceWire.Mixer(1); short[] out=new short[320];
        List<VoiceWire.Peer> all=Arrays.asList(p(1,10,true),p(2,20,true),p(3,30,true));
        m.update(all); m.offer(frame(1,10,0,128),0);m.offer(frame(9,10,0,128),0);
        assertFalse(m.mix(out,0));
        for(int i=0;i<9;i++)m.offer(frame(2,20,i,i==6?128:255),i);
        m.offer(frame(3,30,1,128),9); m.offer(frame(2,20,7,0),9);
        assertTrue(m.mix(out,10));assertEquals(32767,out[20]);
        assertTrue(m.mix(out,10));assertEquals(0,out[20]);assertTrue(m.mix(out,10));assertFalse(m.mix(out,10));
        m.offer(frame(2,20,9,128),10);m.update(Arrays.asList(p(1,10,true),p(2,20,false)));
        m.offer(frame(2,20,10,128),20);m.update(all);assertFalse(m.mix(out,20));
        m.offer(frame(2,20,11,128),20);m.update(Arrays.asList(p(1,10,true),p(2,21,true)));
        m.offer(frame(2,20,12,128),20);assertFalse(m.mix(out,20));
        m.offer(frame(2,21,0,128),20);assertFalse(m.mix(out,300));
        m.offer(frame(2,21,1,0),301);assertTrue(m.mix(out,301));assertEquals(-32124,out[0]);
        assertThrows(IllegalArgumentException.class,()->m.offer(new byte[336],0));
    }
    private static final String TICKET="A".repeat(43);
    private static final String ORIGIN="https://voice.example:444";
    @Test public void immutableOriginNoTicketInUrlNoCookie(){
        Request r=VoiceSession.request(ORIGIN,5,6,TICKET);
        assertEquals("https://voice.example:444/api/communities/5/channels/6/voice",r.url().toString());
        assertEquals("TaktVoice "+TICKET,r.header("Authorization"));assertEquals(ORIGIN,r.header("Origin"));
        assertEquals("1",r.header("X-Takt"));assertEquals(VoiceWire.SUB,r.header("Sec-WebSocket-Protocol"));
        assertNull(r.header("Cookie"));assertNull(r.url().query());
        assertThrows(IllegalArgumentException.class,()->VoiceSession.request("http://voice.example",5,6,TICKET));
        assertThrows(IllegalArgumentException.class,()->VoiceSession.request(ORIGIN+"/redirect",5,6,TICKET));
        assertThrows(IllegalArgumentException.class,()->VoiceSession.request(ORIGIN,5,6,"short"));
    }
    private static class Socket implements WebSocket,WebSocket.Factory {
        volatile Request req;volatile WebSocketListener listener; volatile long queue;
        final List<String> controls=new CopyOnWriteArrayList<>(); final List<ByteString> frames=new CopyOnWriteArrayList<>();
        public WebSocket newWebSocket(Request r,WebSocketListener l){req=r;listener=l;return this;}
        public Request request(){return req;} public long queueSize(){return queue;}
        public boolean send(String c){controls.add(c);return true;}
        public boolean send(ByteString b){frames.add(b);return true;}
        public boolean close(int c,String s){return true;} public void cancel(){}
    }
    private static class Devices implements VoiceSession.Devices {
        final AtomicInteger capture=new AtomicInteger(), played=new AtomicInteger();
        final CountDownLatch done=new CountDownLatch(1),firstPlay=new CountDownLatch(1);
        final java.util.concurrent.atomic.AtomicInteger resets=new java.util.concurrent.atomic.AtomicInteger();
        final java.util.concurrent.atomic.AtomicBoolean unplugged=new java.util.concurrent.atomic.AtomicBoolean();
        @Override public void selectRoutes(String in,String out){resets.incrementAndGet();}
        @Override public boolean maintainRoutes(){return unplugged.getAndSet(false);}

        public boolean capture(short[] f){capture.incrementAndGet();Arrays.fill(f,(short)1000);return true;}
        public void play(short[] f){played.incrementAndGet();firstPlay.countDown();}
        public void stopCapture(){} public void stopPlayback(){} public void close(){done.countDown();}
    }
    private static String roster(boolean on) {
        return "[{\"userId\":1,\"streamId\":10,\"username\":\"one\",\"mic\":"+on+"},"+
             "{\"userId\":2,\"streamId\":20,\"username\":\"two\",\"mic\":true},"+
             "{\"userId\":3,\"streamId\":30,\"username\":\"three\",\"mic\":true}]";
    }
    private static String ready(boolean mic) {
        return "{\"type\":\"ready\",\"version\":1,\"communityId\":5,\"channelId\":6,\"selfId\":1,\"selfStreamId\":10,"+
            "\"codec\":\"pcmu8k40\",\"participants\":"+roster(mic)+"}";
    }
    private static VoiceSession make(Socket w,Devices d,List<String> ends) {
        VoiceSession s=new VoiceSession(5,6,1,new VoiceSession.Events(){
            public void changed(){} public void ended(String reason){ends.add(reason);}
        },d,w); s.connect(ORIGIN,TICKET);return s;
    }
    @Test public void explicitUnmuteAckMuteLeaveAndHeartbeat() throws Exception {
        Socket w=new Socket();Devices d=new Devices();List<String> ends=new CopyOnWriteArrayList<>(); VoiceSession s=make(w,d,ends);
        try{
            w.listener.onMessage(w,ready(false));assertTrue(s.joined());assertFalse(s.wanted());
            w.listener.onMessage(w,ByteString.of(frame(2,20,1,128)));
            assertTrue(d.firstPlay.await(2,TimeUnit.SECONDS));assertEquals(0,d.capture.get());assertTrue(w.frames.isEmpty());
            w.listener.onMessage(w,"{\"type\":\"ping\",\"n\":1}"); assertTrue(w.controls.contains("{\"type\":\"pong\",\"n\":1}"));
            s.mic(true);assertTrue(s.pending());Thread.sleep(120);assertEquals(0,d.capture.get());
            w.listener.onMessage(w,"{\"type\":\"roster\",\"participants\":"+roster(true)+"}");
            for(int i=0;i<200 && w.frames.isEmpty();i++)Thread.sleep(10);
            assertFalse(w.frames.isEmpty());assertEquals(325,w.frames.get(0).size());
            s.mic(false);int n=w.frames.size();Thread.sleep(120);assertEquals(n,w.frames.size());
            w.listener.onMessage(w,"{\"type\":\"roster\",\"participants\":"+roster(false)+"}");assertFalse(s.pending());
            s.leave();assertTrue(d.done.await(2,TimeUnit.SECONDS));assertEquals(Arrays.asList("left"),ends);
        } finally{s.leave();}
    }
    @Test public void notJoinedForWrongScopeOrHotMicrophone() throws Exception {
        for(String data:Arrays.asList(ready(true),ready(false).replace("\"channelId\":6","\"channelId\":99"),
                ready(false).replace("\"streamId\":30","\"streamId\":20"))){
            Socket w=new Socket();Devices d=new Devices();List<String> ends=new ArrayList<>();VoiceSession s=make(w,d,ends);
            w.listener.onMessage(w,data);assertFalse(s.joined());assertEquals(0,d.capture.get());
            assertEquals(Arrays.asList("protocol"),ends);assertTrue(d.done.await(2,TimeUnit.SECONDS));
        }
    }
    @Test public void routeSwitchAndDisconnectNeverAutoUnmute() throws Exception {
        Socket w=new Socket();Devices d=new Devices();List<String> ends=new CopyOnWriteArrayList<>();
        VoiceSession s=make(w,d,ends);
        try{
            w.listener.onMessage(w,ready(false));
            // Before any explicit mic action, route setup may occur but no capture.
            for(int i=0;i<100 && d.resets.get()<1;i++)Thread.sleep(10);
            assertTrue(d.resets.get()>0);assertEquals(0,d.capture.get());
            s.mic(true);w.listener.onMessage(w,"{\"type\":\"roster\",\"participants\":"+roster(true)+"}");
            for(int i=0;i<100&&w.frames.isEmpty();i++)Thread.sleep(10);assertFalse(w.frames.isEmpty());
            s.selectRoutes(VoiceSettings.deviceKey(true,15,"","mic"),"");
            int before=w.frames.size();assertFalse(s.wanted());assertTrue(w.controls.contains("{\"type\":\"mic\",\"enabled\":false}"));
            w.listener.onMessage(w,"{\"type\":\"roster\",\"participants\":"+roster(false)+"}");
            Thread.sleep(150);assertEquals(before,w.frames.size());assertTrue(d.resets.get()>=2);
            s.mic(true);w.listener.onMessage(w,"{\"type\":\"roster\",\"participants\":"+roster(true)+"}");
            for(int n=0;n<100&&w.frames.size()==before;n++)Thread.sleep(10);
            assertTrue(w.frames.size()>before);
            d.unplugged.set(true);
            for(int n=0;n<100&&s.wanted();n++)Thread.sleep(10);
            assertFalse(s.wanted());w.listener.onMessage(w,"{\"type\":\"roster\",\"participants\":"+roster(false)+"}");
            before=w.frames.size();Thread.sleep(150);assertEquals(before,w.frames.size());
            s.leave();assertTrue(d.done.await(2,TimeUnit.SECONDS));
        }finally{s.leave();}
    }
}
