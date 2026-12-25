package app.takt.mobile;

import java.nio.ByteBuffer;
import java.util.*;
import java.util.concurrent.CopyOnWriteArrayList;
import okhttp3.*;
import okio.ByteString;
import org.junit.Test;
import static org.junit.Assert.*;

public final class MediaTest {
    // Synthetic two-color rectangle generated with a JPEG encoder, no camera/screen.
    private static final byte[] JPEG=Base64.getDecoder().decode("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA8LDA0MCg8NDA0REA8SFyYZFxUVFy8iJBwmODE7OjcxNjU9RVhLPUFUQjU2TWlOVFteY2RjPEpsdGxgc1hhY1//2wBDARARERcUFy0ZGS1fPzY/X19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX1//wAARCAAYACADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwClRRRWB4Jl0UUV7h6JqUUUV4Z5xl0UUV7h6J//2Q==");
    private static final String TICKET="A".repeat(43),ORIGIN="https://video.example";
    static class Wire implements WebSocket,WebSocket.Factory {
        WebSocketListener listener;Request req;long queued;
        final List<String> controls=new CopyOnWriteArrayList<>();
        final List<ByteString> frames=new CopyOnWriteArrayList<>();
        public WebSocket newWebSocket(Request r,WebSocketListener l){req=r;listener=l;return this;}
        public Request request(){return req;}public long queueSize(){return queued;}
        public boolean send(String s){controls.add(s);return true;}
        public boolean send(ByteString b){frames.add(b);return true;}
        public boolean close(int code,String reason){return true;}public void cancel(){}
        void event(String s){listener.onMessage(this,s);}
        void frame(long owner,long stream,long seq,byte[] jpg){
            listener.onMessage(this,ByteString.of(ByteBuffer.allocate(17+jpg.length).put((byte)2)
                .putLong(owner).putInt((int)stream).putInt((int)seq).put(jpg).array()));
        }
    }
    static final String PEERS="[{\"userId\":1,\"username\":\"one\"},{\"userId\":2,\"username\":\"two\"}]";
    static String stream(long id,long owner,String kind,boolean ctl,long controller){
        return "{\"streamId\":"+id+",\"ownerId\":"+owner+",\"kind\":\""+kind+"\",\"width\":32,\"height\":24,\"fps\":2,\"controlCapable\":"+ctl+",\"controllerId\":"+controller+"}";
    }
    static String ready(String streams){return "{\"type\":\"ready\",\"version\":1,\"communityId\":5,\"channelId\":6,\"selfId\":1,\"codec\":\"jpeg1\",\"participants\":"+PEERS+",\"streams\":"+streams+"}";}
    static String roster(String streams){return "{\"type\":\"roster\",\"participants\":"+PEERS+",\"streams\":"+streams+"}";}
    static MediaSession make(Wire w,List<String> ends){
        MediaSession s=new MediaSession(5,6,1,new MediaSession.Events(){public void changed(){}public void ended(String why){ends.add(why);}},w);
        s.connect(ORIGIN,TICKET);return s;
    }
    @Test public void boundedSyntheticJpegAndPointerCoordinates(){
        assertArrayEquals(new int[]{32,24},VisualImage.jpegSize(JPEG));
        assertArrayEquals(JPEG,VisualImage.withoutMetadata(JPEG));
        assertThrows(IllegalArgumentException.class,()->VisualImage.validate(JPEG,24,32));
        assertThrows(IllegalArgumentException.class,()->VisualImage.jpegSize(Arrays.copyOf(JPEG,JPEG.length-1)));
        int[] size=VisualImage.fit(1080,2400,960);assertTrue(VisualImage.dimensions(size[0],size[1]));
        assertNull(VisualImage.normalize(1,1,200,100,32,24)); // letterbox
        assertArrayEquals(new int[]{32768,32768},VisualImage.normalize(100,50,200,100,32,24));
    }
    @Test public void separateAuthenticatedMediaExplicitStartAndStop(){
        Wire w=new Wire();List<String> ends=new ArrayList<>();MediaSession s=make(w,ends);
        try{
            assertEquals("https://video.example/api/communities/5/channels/6/media",w.req.url().toString());
            assertEquals("TaktMedia "+TICKET,w.req.header("Authorization"));assertNull(w.req.header("Cookie"));
            assertEquals(MediaSession.SUB,w.req.header("Sec-WebSocket-Protocol"));assertNull(w.req.url().query());
            w.event(ready("[]"));assertTrue(s.ready());assertFalse(s.frame(1,JPEG));
            final long[] started={0};
            s.start("camera",32,24,2,new MediaSession.Start(){public void ready(MediaSession.Stream st){started[0]=st.id;}public void failed(String why){fail(why);}});
            assertFalse(s.frame(11,JPEG));assertTrue(w.controls.get(0).contains("\"controlCapable\":false"));
            w.event("{\"type\":\"started\",\"streamId\":11,\"kind\":\"camera\",\"width\":32,\"height\":24,\"fps\":2}");
            assertEquals(11,started[0]);w.event(roster("["+stream(11,1,"camera",false,0)+"]"));
            assertTrue(s.frame(11,JPEG));assertFalse(s.frame(11,JPEG));assertEquals(1,w.frames.size());
            ByteBuffer packet=ByteBuffer.wrap(w.frames.get(0).toByteArray());assertEquals(1,packet.get());assertEquals(11,packet.getInt());
            s.stop();assertFalse(s.frame(11,JPEG));
            w.event("{\"type\":\"stopped\",\"streamId\":11}");w.event(roster("[]"));
            assertNull(s.own());assertTrue(s.ready());
        }finally{s.close("left");}
    }
    @Test public void subscribedViewerGrantAndRevocationOnlyPointer(){
        Wire w=new Wire();List<String> ends=new ArrayList<>();MediaSession s=make(w,ends);
        try{
            String screen=stream(21,2,"screen",true,0);
            w.event(ready("["+screen+"]"));s.watch(21);
            w.frame(2,21,0,JPEG);assertNull(s.takeFrame());
            w.event("{\"type\":\"watching\",\"streamId\":21,\"enabled\":true}");
            w.frame(2,21,1,JPEG);assertEquals(21,s.takeFrame().stream);w.frame(2,21,1,JPEG);assertNull(s.takeFrame());
            int before=w.controls.size();s.pointer(20,30);assertEquals(before,w.controls.size());
            s.requestPointer();w.event("{\"type\":\"control.granted\",\"streamId\":21,\"grantId\":9,\"ownerId\":2,\"controllerId\":1,\"expiresIn\":120}");
            w.event(roster("["+stream(21,2,"screen",true,1)+"]"));
            assertTrue(s.pointerAllowed());s.pointer(100,200);String pointer=w.controls.get(w.controls.size()-1);
            assertTrue(pointer.contains("\"type\":\"input\""));assertTrue(pointer.contains("\"x\":100"));assertFalse(pointer.contains("key"));assertFalse(pointer.contains("button"));
            w.event("{\"type\":\"control.revoked\",\"streamId\":21,\"grantId\":9,\"reason\":\"owner\"}");
            before=w.controls.size();assertFalse(s.pointerAllowed());s.pointer(1,2);assertEquals(before,w.controls.size());
            s.watch(0);w.event("{\"type\":\"watching\",\"streamId\":21,\"enabled\":false}");
            w.frame(2,21,2,JPEG);assertNull(s.takeFrame());
        }finally{s.close("left");}
    }
    @Test public void wrongScopeOrCameraControlFailsClosed(){
        for(String event:Arrays.asList(ready("[]").replace("\"channelId\":6","\"channelId\":7"),ready("["+stream(2,2,"camera",true,0)+"]"))){
            Wire w=new Wire();List<String> ends=new ArrayList<>();MediaSession s=make(w,ends);w.event(event);
            assertFalse(s.ready());assertEquals(Arrays.asList("protocol"),ends);
        }
    }
}
