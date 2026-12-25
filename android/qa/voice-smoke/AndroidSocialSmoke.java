package app.takt.mobile;

import java.awt.image.BufferedImage;
import java.io.ByteArrayOutputStream;
import javax.imageio.ImageIO;
import java.util.Arrays;
import java.util.Random;
import java.util.UUID;
import org.json.JSONObject;
import static app.takt.mobile.Api.object;

/** Real loopback TLS with synthetic users and a programmatically generated avatar. No handset or real data. */
public final class AndroidSocialSmoke {
    static void check(boolean ok,String why){if(!ok)throw new AssertionError(why);}
    static JSONObject action(Api a,Object... args)throws Exception{return a.call("action",object(args));}
    static void denied(Api a,String path,JSONObject body)throws Exception{
        try{a.call(path,body);throw new AssertionError("unauthorized result");}
        catch(Api.Failure f){check(f.status==403||f.status==404||f.status==409,"unexpected denial "+f.status);}
    }
    static void avatarDenied(Api a,long owner)throws Exception{
        try{a.avatar(owner);throw new AssertionError("unauthorized avatar");}
        catch(Api.Failure f){check(f.status==403||f.status==404,"unexpected denial");}
    }
    public static void main(String[] args)throws Exception{
        System.setProperty("javax.net.ssl.trustStorePassword",java.util.Objects.requireNonNull(System.getenv("TAKT_SMOKE_STORE_PASS")));
        String origin=args[0];check(origin.matches("https://127\\.0\\.0\\.1:[0-9]+"),"loopback only");
        Api a=new Api(origin),b=new Api(origin),c=new Api(origin);
        Api[] users={a,b,c};long[] id=new long[3];
        for(int i=0;i<3;i++)id[i]=users[i].call("register",object("username","social_"+i,"password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");
        long me=id[0],peer=id[1],other=id[2];
        SocialData.Profile own=SocialData.profile(a.call("profile",null),me);
        check(own.username.equals("social_0")&&!own.avatar,"initial profile");
        own=SocialData.profile(action(a,"action","profile.update","displayName","Synthetic name","about","Synthetic bio"),me);
        check(own.displayName.equals("Synthetic name")&&own.about.equals("Synthetic bio"),"profile update");
        BufferedImage synthetic=new BufferedImage(128,128,BufferedImage.TYPE_INT_RGB);
        Random random=new Random(1772);
        for(int y=0;y<128;y++)for(int x=0;x<128;x++)synthetic.setRGB(x,y,random.nextInt(1<<24));
        ByteArrayOutputStream out=new ByteArrayOutputStream();ImageIO.write(synthetic,"jpeg",out);
        byte[] image=AvatarImage.checked(VisualImage.withoutMetadata(out.toByteArray()));
        check(image.length>4096,"oversize compared with ordinary JSON");
        own=SocialData.profile(a.call("profile/avatar",object("jpeg",AvatarImage.base64(image))),me);
        check(own.avatar&&Arrays.equals(image,a.avatar(me)),"own avatar");
        avatarDenied(c,me);denied(c,"profiles/"+me,null);
        check(SocialData.lookup(a.call("contacts/lookup",object("username","SOCIAL_1")),"SOCIAL_1",me).relation.equals("none"),"exact lookup");
        action(a,"action","contact.request","username","social_1");
        check(SocialData.contacts(b.call("contacts",null),peer).get(0).relation.equals("incoming"),"incoming");
        denied(a,"action",object("action","dm.send","userId",peer,"text","not yet","clientNonce",new Protocol.Draft().nonceFor("not yet")));
        action(b,"action","contact.decline","userId",me);
        action(a,"action","contact.request","username","social_1");
        action(a,"action","contact.cancel","userId",peer);
        action(a,"action","contact.request","username","social_1");
        action(b,"action","contact.accept","userId",me);
        check(SocialData.contacts(a.call("contacts",null),me).get(0).relation.equals("friend"),"mutual friend");
        check(SocialData.profile(b.call("profiles/"+me,null),me).avatar&&Arrays.equals(image,b.avatar(me)),"friend avatar");
        SocialData.Conversation cv=SocialData.conversations(a.call("dms",null),me).get(0);
        check(cv.canSend&&!cv.hasMessages,"empty friend inbox");
        String text="synthetic text";String nonce=new Protocol.Draft().nonceFor(text);
        JSONObject payload=object("action","dm.send","userId",peer,"text",text,"clientNonce",nonce);
        long first=SocialData.sent(a.call("action",payload),me,peer,text).id;
        check(first==SocialData.sent(a.call("action",payload),me,peer,text).id,"idempotent retry");
        String reply="reply";SocialData.sent(action(b,"action","dm.send","userId",me,"text",reply,"clientNonce",new Protocol.Draft().nonceFor(reply)),peer,me,reply);
        SocialData.History page=new SocialData.History(b.call(SocialData.path(me,0),null),peer,me,0);
        check(page.canSend&&page.messages.size()==2&&page.messages.get(0).id==first,"both histories");
        denied(c,SocialData.path(me,0),null);
        denied(c,"action",object("action","dm.send","userId",me,"text","other","clientNonce",new Protocol.Draft().nonceFor("other")));
        action(a,"action","contact.remove","userId",peer);
        page=new SocialData.History(a.call(SocialData.path(peer,0),null),me,peer,0);
        check(!page.canSend&&page.messages.size()==2,"removed friend readonly");
        action(a,"action","contact.block","username","social_1");
        avatarDenied(b,me);denied(b,"contacts/lookup",object("username","social_0"));
        check(!new SocialData.History(b.call(SocialData.path(me,0),null),peer,me,0).canSend,"blocked readonly");
        action(a,"action","contact.unblock","userId",peer);
        check(!new SocialData.History(a.call(SocialData.path(peer,0),null),me,peer,0).canSend,"unblock not a friend");
        own=SocialData.profile(a.call("profile/avatar",object("jpeg",JSONObject.NULL)),me);check(!own.avatar,"remove avatar");
        avatarDenied(a,me);
        System.out.println("PASS: real TLS Android Api 3 synthetic accounts, profile edit, "+image.length+"B metadata-free avatar upload/read/denied/delete, exact lookup, incoming/outgoing decline/cancel/accept/remove/block/unblock, mutual-only send, same nonce retry, participant-only history readonly after removal/block, outsider denied.");
    }
}
