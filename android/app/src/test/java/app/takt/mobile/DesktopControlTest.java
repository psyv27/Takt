package app.takt.mobile;

import java.util.*;
import org.json.JSONObject;
import org.junit.Test;
import static org.junit.Assert.*;

public final class DesktopControlTest {
    static final String TOKEN="A".repeat(43),ORIGIN="https://control.example";
    @Test public void v3NegotiationFallsBackOnlyToExplicitOldTicket()throws Exception{
        List<Integer> versions=new ArrayList<>();
        Api.MediaTicket t=Api.visualTicket("media",(route,body)->{
            int v=body.optInt("version",1);versions.add(v);
            if(v>1)throw new Api.Failure(400,"invalid_request");
            return Api.object("ticket",TOKEN,"expiresIn",15);
        });
        assertEquals(Arrays.asList(3,2,1),versions);assertEquals(1,t.version);
        versions.clear();t=Api.visualTicket("media",(route,body)->{
            int v=body.optInt("version",1);versions.add(v);
            return Api.object("ticket",TOKEN,"expiresIn",15,"version",3);
        });
        assertEquals(3,t.version);assertEquals(Arrays.asList(3),versions);
        for(int code:new int[]{401,403,404,408,429,503}){
            versions.clear();
            assertThrows(Api.Failure.class,()->Api.visualTicket("media",(route,body)->{
                versions.add(body.optInt("version",1));throw new Api.Failure(code,"invalid_request");
            }));assertEquals(Arrays.asList(3),versions);
        }
        assertEquals("takt.media.jpeg.control.v3",MediaSession.request(ORIGIN,1,2,TOKEN,3).header("Sec-WebSocket-Protocol"));
        assertNull(MediaSession.request(ORIGIN,1,2,TOKEN,3).header("Cookie"));
    }
    @Test public void grantIsSeparateFromArmingExpiryAndIdentity(){
        DesktopControl d=new DesktopControl();d.begin(12,2,100);
        assertFalse(d.grant(12,1,2,8,101));assertTrue(d.pending(12,4,102));
        assertFalse(d.grant(12,3,2,8,103));assertFalse(d.grant(12,4,3,8,103));
        assertTrue(d.grant(12,4,2,8,104));assertFalse(d.permitted(105));
        assertFalse(d.arm(12,9,2,58,106));assertTrue(d.arm(12,8,2,58,107));
        assertTrue(d.permitted(108));assertFalse(d.arm(12,8,2,60,109));
        assertTrue(d.rate("move",200));assertFalse(d.rate("move",239));assertTrue(d.rate("move",240));
        assertTrue(d.rate("click",300));assertFalse(d.rate("scroll",424));assertTrue(d.rate("scroll",425));
        assertFalse(d.permitted(58108));d.clear();assertFalse(d.busy());
        d.begin(4,2,100);assertTrue(d.pending(4,6,101));assertTrue(d.grant(4,6,2,8,102));
        assertTrue(d.expiredGrant(12102));assertFalse(d.arm(4,8,2,48,12102));
    }
    @Test public void exactPrintableScalarNoSystemKeysOrImplicitClick(){
        for(String value:Arrays.asList("a","Ж","é"," ","😀","1","+","\u0301"))assertTrue(value,DesktopControl.scalar(value));
        for(String value:Arrays.asList("","ab","\n","\u0000","\u200d","\u2028","\u2029","\ue000","\ud800","\udfff"))
            assertFalse(DesktopControl.scalar(value));
        assertNull(DesktopControl.keyboard("Alt+F4"));assertNull(DesktopControl.keyboard("Ctrl"));
        assertNotNull(DesktopControl.keyboard("Enter"));assertNotNull(DesktopControl.keyboard("ArrowLeft"));
        assertNull(DesktopControl.click(-1,10,"left"));assertNull(DesktopControl.click(1,10,"middle"));assertNull(DesktopControl.scroll(0,0,0));
        DesktopTarget target=new DesktopTarget();target.bind(1,2);
        assertFalse(target.select(1,1,200,100,32,24));assertTrue(target.select(100,50,200,100,32,24));
        assertEquals(32768,target.x());assertEquals(32768,target.y());assertFalse(target.clicked());
        target.leftClick();assertTrue(target.clicked());target.select(110,50,200,100,32,24);assertFalse(target.clicked());
        target.bind(1,3);assertFalse(target.selected());
    }
    static String stream(long controller,boolean armed){
        return "{\"streamId\":21,\"ownerId\":2,\"kind\":\"screen\",\"width\":32,\"height\":24,\"fps\":2,\"controlCapable\":true,\"controllerId\":0,\"profile\":\"legacy\",\"desktopCapable\":true,\"desktopControllerId\":"+controller+",\"desktopArmed\":"+armed+"}";
    }
    static String ready(){return MediaTest.ready("["+stream(0,false)+"]").replace("\"version\":1","\"version\":3").replace("jpeg1","jpeg2");}
    static MediaSession make(MediaTest.Wire wire,List<String> ended){
        MediaSession s=new MediaSession(5,6,1,new MediaSession.Events(){public void changed(){}public void ended(String why){ended.add(why);}},wire,3);
        s.connect(ORIGIN,TOKEN);wire.event(ready());assertTrue(s.ready());
        s.watch(21);wire.event("{\"type\":\"watching\",\"streamId\":21,\"enabled\":true}");
        return s;
    }
    // Same known 32×24 synthetic baseline JPEG as MediaTest; no desktop JDK image APIs.
    static byte[] jpeg(){
        return Base64.getDecoder().decode("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA8LDA0MCg8NDA0REA8SFyYZFxUVFy8iJBwmODE7OjcxNjU9RVhLPUFUQjU2TWlOVFteY2RjPEpsdGxgc1hhY1//2wBDARARERcUFy0ZGS1fPzY/X19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX1//wAARCAAYACADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwClRRRWB4Jl0UUV7h6JqUUUV4Z5xl0UUV7h6J//2Q==");
    }
    @Test public void explicitControllerEventsOnlyAfterHostArmsAndFreshFrame()throws Exception{
        MediaTest.Wire w=new MediaTest.Wire();List<String> ended=new ArrayList<>();MediaSession s=make(w,ended);
        try{
            assertTrue(s.desktopRequestAvailable());assertFalse(s.desktopClick(1,2,"left"));s.requestDesktop();
            assertTrue(s.desktopPending());assertFalse(s.desktopMove(1,2));
            w.event("{\"type\":\"desktop.pending\",\"streamId\":21,\"requestId\":3}");
            w.event("{\"type\":\"desktop.granted\",\"streamId\":21,\"requestId\":3,\"grantId\":9,\"ownerId\":2,\"controllerId\":1,\"expiresIn\":60}");
            w.event(MediaTest.roster("["+stream(1,false)+"]"));
            assertTrue(s.desktopAwaitingArm());assertFalse(s.desktopClick(1,2,"left"));
            w.event("{\"type\":\"desktop.armed\",\"streamId\":21,\"grantId\":9,\"ownerId\":2,\"controllerId\":1,\"expiresIn\":59}");
            w.event(MediaTest.roster("["+stream(1,true)+"]"));
            assertTrue(s.desktopArmed());assertFalse(s.desktopAllowed());assertFalse(s.desktopMove(1,2));
            w.frame(2,21,1,jpeg());assertTrue(s.desktopAllowed());assertTrue(s.desktopMove(123,234));
            Thread.sleep(130);assertTrue(s.desktopClick(123,234,"left"));Thread.sleep(130);assertTrue(s.desktopScroll(123,234,-2));
            Thread.sleep(130);assertTrue(s.desktopText("Ж"));Thread.sleep(130);assertTrue(s.desktopKey("Enter"));
            assertFalse(s.desktopText("ab"));assertFalse(s.desktopKey("Ctrl+Esc"));
            List<JSONObject> delivered=new ArrayList<>();
            for(String line:w.controls){JSONObject j=new JSONObject(line);if(j.getString("type").equals("desktop.input"))delivered.add(j);}
            assertEquals(5,delivered.size());String[] eventTypes={"move","click","scroll","text","key"};
            for(int i=0;i<5;i++){JSONObject j=delivered.get(i);assertEquals(i,j.getLong("seq"));assertEquals(9,j.getLong("grantId"));assertEquals(eventTypes[i],j.getJSONObject("event").getString("type"));}
            w.event("{\"type\":\"desktop.revoked\",\"streamId\":21,\"grantId\":9,\"reason\":\"owner\"}");
            int before=w.controls.size();assertFalse(s.desktopClick(1,2,"left"));assertEquals(before,w.controls.size());
            assertFalse(s.desktopBusy());assertTrue(ended.isEmpty());
        }finally{s.close("left");}
    }
    @Test public void AndroidSourceNeverAdvertisesDesktopInjection(){
        MediaTest.Wire w=new MediaTest.Wire();List<String> ended=new ArrayList<>();
        MediaSession s=new MediaSession(5,6,1,new MediaSession.Events(){public void changed(){}public void ended(String why){ended.add(why);}},w,3);
        try{
            s.connect(ORIGIN,TOKEN);w.event(MediaTest.ready("[]").replace("\"version\":1","\"version\":3").replace("jpeg1","jpeg2"));
            s.start("screen",32,24,2,VisualProfile.LEGACY,new MediaSession.Start(){
                public void ready(MediaSession.Stream stream){}public void failed(String why){fail(why);}
            });
            JSONObject start=new JSONObject(w.controls.get(0));
            assertFalse(start.getBoolean("desktopCapable"));assertFalse(start.getBoolean("controlCapable"));
            w.event("{\"type\":\"started\",\"streamId\":22,\"kind\":\"screen\",\"width\":32,\"height\":24,\"fps\":2,\"profile\":\"legacy\",\"desktopCapable\":false}");
            assertNotNull(s.own());assertFalse(s.own().desktopCapable);
            assertFalse(s.desktopRequestAvailable());
        }catch(Exception invalid){throw new AssertionError(invalid);}finally{s.close("left");}
    }
    @Test public void stopWithQueuedRequestClosesInsteadOfSendingLateControl(){
        MediaTest.Wire w=new MediaTest.Wire();List<String> ended=new ArrayList<>();MediaSession s=make(w,ended);
        s.requestDesktop();int before=w.controls.size();w.queued=14;
        s.stopDesktop();assertFalse(s.ready());assertFalse(s.desktopBusy());
        assertEquals(before,w.controls.size());assertEquals(Arrays.asList("control_slow"),ended);
    }
    @Test public void canceledPendingAndStaleGrantNeverEnableControl(){
        MediaTest.Wire w=new MediaTest.Wire();List<String> ended=new ArrayList<>();MediaSession s=make(w,ended);
        try{
            s.requestDesktop();w.event("{\"type\":\"desktop.pending\",\"streamId\":21,\"requestId\":4}");
            s.stopDesktop();assertEquals(0,s.watched());assertFalse(s.desktopBusy());
            w.event("{\"type\":\"desktop.granted\",\"streamId\":21,\"requestId\":4,\"grantId\":10,\"ownerId\":2,\"controllerId\":1,\"expiresIn\":60}");
            assertFalse(s.desktopArmed());assertTrue(w.controls.get(w.controls.size()-1).contains("desktop.revoke"));
            assertFalse(s.desktopClick(7,7,"left"));
            assertTrue(ended.isEmpty());
        }finally{s.close("left");}
    }
}
