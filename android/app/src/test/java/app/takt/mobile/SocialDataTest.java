package app.takt.mobile;

import org.junit.Test;
import static org.junit.Assert.*;
import static app.takt.mobile.Api.object;
import org.json.JSONArray;
import org.json.JSONObject;
import java.util.Base64;
import java.util.Arrays;
import java.io.ByteArrayInputStream;

public class SocialDataTest {
    private static final String JPEG="/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgFBgcGBQgHBgcJCAgJDBMMDAsLDBgREg4THBgdHRsYGxofIywlHyEqIRobJjQnKi4vMTIxHiU2OjYwOiwwMTD/2wBDAQgJCQwKDBcMDBcwIBsgMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDD/wAARCACAAIADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDmaKKK9w4QooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigD/9k=";
    private static JSONObject profile(long id,String name,String relation,boolean hasAvatar,long version){
        JSONObject j=object("userId",id,"username",name,"displayName","Имя "+name,"about","О себе",
                "hasAvatar",hasAvatar,"avatarVersion",version);
        if(relation!=null)try{j.put("relation",relation);}catch(Exception e){throw new AssertionError(e);}
        return j;
    }
    @Test public void profileAndExactContactIdentity()throws Exception{
        SocialData.Profile p=SocialData.profile(object("profile",profile(2,"friend_2",null,true,4)),2);
        assertEquals("friend_2",p.username);assertEquals("Имя friend_2",p.displayName);assertTrue(p.avatar);
        assertThrows(org.json.JSONException.class,()->SocialData.profile(object("profile",profile(2,"friend_2",null,true,4)),3));
        assertTrue(SocialData.username("User_123"));assertFalse(SocialData.username("a/b?"));
        assertEquals(2,SocialData.lookup(object("contact",object("userId",2,"username","friend_2","relation","none")),"FRIEND_2",1).id);
        assertThrows(org.json.JSONException.class,()->SocialData.lookup(object("contact",object("userId",1,"username","friend_2","relation","none")),"friend_2",1));
        assertThrows(org.json.JSONException.class,()->SocialData.lookup(object("contact",object("userId",2,"username","another","relation","none")),"friend_2",1));
        assertTrue(SocialData.validProfileText("Emil 👨‍💻",64));assertFalse(SocialData.validProfileText("a\nb",160));assertFalse(SocialData.validProfileText("a\u202eb",160));
        assertFalse(SocialData.validProfileText("x".repeat(65),64));
    }
    @Test public void contactsUniqueAndConversationsBoundToParticipants()throws Exception{
        JSONArray contacts=new JSONArray().put(profile(2,"friend_2","friend",true,1)).put(profile(3,"friend_3","blocked",false,5));
        assertEquals(2,SocialData.contacts(object("contacts",contacts),1).size());
        contacts.put(profile(2,"friend_2","incoming",false,0));
        assertThrows(org.json.JSONException.class,()->SocialData.contacts(object("contacts",contacts),1));
        JSONObject readonly=object("userId",2,"username","friend_2","relation","none","canSend",false,
                "hasMessages",true,"lastMessageId",5,"updatedAt",123);
        assertFalse(SocialData.conversations(object("conversations",new JSONArray().put(readonly)),1).get(0).canSend);
        readonly.put("canSend",true);
        assertThrows(org.json.JSONException.class,()->SocialData.conversations(object("conversations",new JSONArray().put(readonly)),1));
    }
    private static JSONObject message(long mid,long sender,String text){return object("id",mid,"senderId",sender,"username",sender==1?"actor_1":"friend_2","text",text,"createdAt",123);}
    private static JSONObject history(boolean canSend,boolean more,JSONObject... messages){
        JSONArray a=new JSONArray();for(JSONObject m:messages)a.put(m);
        return object("peerId",2,"canSend",canSend,"hasMore",more,"messages",a);
    }
    @Test public void paginationOrderingScopedSendAndReadonly(){
        try{
            SocialData.Window w=new SocialData.Window();
            assertTrue(w.add(new SocialData.History(history(true,true,message(10,1,"ten"),message(11,2,"eleven")),1,2,0),false));
            assertTrue(w.more);assertEquals(10,w.first());assertEquals(2,w.rows.size());
            assertTrue(w.add(new SocialData.History(history(true,false,message(8,2,"eight"),message(9,1,"nine")),1,2,10),true));
            assertFalse(w.more);assertEquals(8,w.first());assertEquals(4,w.rows.size());
            assertTrue(w.add(new SocialData.History(history(false,true,message(11,2,"eleven"),message(12,1,"twelve")),1,2,0),false));
            assertFalse(w.canSend);assertEquals(5,w.rows.size());assertFalse(w.more);
            assertTrue(w.add(new SocialData.History(history(false,true,message(100,1,"gap")),1,2,0),false));
            assertEquals(1,w.rows.size());assertTrue(w.more); // never silently display a discontinuous history
            assertEquals("dms/2/messages/before/100",SocialData.path(2,100));
            assertThrows(org.json.JSONException.class,()->new SocialData.History(history(true,false,message(9,3,"foreign")),1,2,0));
            assertThrows(org.json.JSONException.class,()->new SocialData.History(history(true,false,message(10,1,"later")),1,2,10));
            assertThrows(org.json.JSONException.class,()->new SocialData.History(history(true,false,message(10,1,"later"),message(9,2,"unordered")),1,2,0));
            assertThrows(org.json.JSONException.class,()->SocialData.sent(object("peerId",3,"message",message(1,1,"hi")),1,2,"hi"));
            assertEquals(13,SocialData.sent(object("peerId",2,"message",message(13,1,"ok")),1,2,"ok").id);
        }catch(Exception e){throw new AssertionError(e);}
    }
    @Test public void avatarBoundMetadataAndCanonicalEncoding()throws Exception{
        byte[] jpeg=Base64.getDecoder().decode(JPEG);
        assertEquals(JPEG,AvatarImage.base64(jpeg));
        byte[] extra=new byte[jpeg.length+9];
        System.arraycopy(jpeg,0,extra,0,2);System.arraycopy(new byte[]{(byte)255,(byte)225,0,7,1,2,3,4,5},0,extra,2,9);
        System.arraycopy(jpeg,2,extra,11,jpeg.length-2);
        assertThrows(IllegalArgumentException.class,()->AvatarImage.checked(extra));
        assertArrayEquals(jpeg,AvatarImage.checked(VisualImage.withoutMetadata(extra)));
        assertThrows(IllegalArgumentException.class,()->AvatarImage.checked(new byte[AvatarImage.MAX_JPEG+1]));
        assertArrayEquals(new int[]{768,384},AvatarImage.target(4000,2000));
        assertThrows(IllegalArgumentException.class,()->AvatarImage.target(8192,8192));
        assertThrows(java.io.IOException.class,()->AvatarImage.read(new ByteArrayInputStream(jpeg),jpeg.length-1));
        assertArrayEquals(jpeg,AvatarImage.read(new ByteArrayInputStream(jpeg),jpeg.length));
    }
}
