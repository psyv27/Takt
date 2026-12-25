package app.takt.mobile;

import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;
import org.junit.Test;
import static org.junit.Assert.*;

public final class RoomCatalogTest {
    private static RoomCatalog.Entry entry(long id,String name,String kind,boolean openable){
        return new RoomCatalog.Entry(id,name,kind,"member",openable);
    }
    @Test public void unicodeNamesAndWhitespacePreserveExactDisplay(){
        RoomCatalog.Entry text=entry(11,"Общий Чат","text",true);
        RoomCatalog.Entry voice=entry(19,"ОБЩИЙ  ЧАТ","voice",true);
        RoomCatalog.Entry other=entry(23,"Café ƏLİ","community",true);
        RoomCatalog.Entry width=entry(27,"Ｆｒｉｅｎｄｓ","community",true);
        List<RoomCatalog.Entry> all=Arrays.asList(text,voice,other,width);
        List<RoomCatalog.Entry> result=RoomCatalog.filter(all," \tОБЩИЙ\u00a0чат\u2003 ");
        assertEquals(Arrays.asList(11L,19L),result.stream().map(e->e.id).collect(Collectors.toList()));
        assertEquals("Общий Чат",result.get(0).name);
        assertEquals("ОБЩИЙ  ЧАТ",result.get(1).name);
        assertEquals(Arrays.asList(other),RoomCatalog.filter(all,"CAFE\u0301"));
        assertEquals(Arrays.asList(width),RoomCatalog.filter(all,"friends"));
        assertEquals(all,RoomCatalog.filter(all," \u2002\t "));
        assertTrue(RoomCatalog.filter(all,"несуществующая комната").isEmpty());
        assertEquals("team alpha",RoomCatalog.normalize(" TEAM\u00a0\u2003Alpha  "));
    }
    @Test public void metadataOnlyResultNeverOpensUnauthorizedRoom(){
        RoomCatalog.Entry adminText=entry(42,"Admins only metadata","text",false);
        RoomCatalog.Entry adminVoice=entry(43,"Admins only metadata","voice",false);
        RoomCatalog.Entry memberRoom=entry(44,"Game room","voice",true);
        List<RoomCatalog.Entry> all=Arrays.asList(adminText,adminVoice,memberRoom);
        List<RoomCatalog.Entry> matches=RoomCatalog.filter(all,"admins");
        assertEquals(2,matches.size());assertEquals(42,matches.get(0).id);assertEquals(43,matches.get(1).id);
        for(RoomCatalog.Entry e:matches)assertEquals(RoomCatalog.Destination.NONE,e.destination());
        assertFalse(RoomCatalog.callAllowed(all,43));assertTrue(RoomCatalog.callAllowed(all,44));
        assertEquals(RoomCatalog.Destination.VOICE_VIEW,memberRoom.destination());
        assertEquals(RoomCatalog.Destination.TEXT,entry(50,"Chat","text",true).destination());
        assertEquals(RoomCatalog.Destination.COMMUNITY,entry(51,"Team","community",true).destination());
    }
    @Test public void searchNeverReinterpretsActiveCallOrAutomaticallyJoins(){
        RoomCatalog.Entry active=entry(10,"Friends","voice",true);
        RoomCatalog.Entry other=entry(12,"Music","voice",true);
        RoomCatalog.Entry text=entry(13,"News","text",true);
        List<RoomCatalog.Entry> all=Arrays.asList(active,other,text);
        VoiceNavigation nav=new VoiceNavigation();
        assertFalse(nav.navigate(1,active.id,active.name));
        assertNull(nav.active()); // viewing the room never joins
        VoiceNavigation.Call call=nav.begin();assertNotNull(call);
        assertFalse(nav.navigate(1,0,"")); // navigate catalog, same community
        assertTrue(nav.isCurrent(call));
        List<RoomCatalog.Entry> hidden=RoomCatalog.filter(all,"news");
        assertEquals(Arrays.asList(text),hidden);
        assertTrue(RoomCatalog.callAllowed(all,call.channel)); // full catalog remains valid
        assertTrue(nav.isCurrent(call));assertEquals(active.id,nav.active().channel);
        assertFalse(nav.navigate(1,active.id,active.name)); // same-room selection
        assertTrue(nav.isCurrent(call));
        assertTrue(nav.navigate(1,other.id,other.name)); // selecting another voice pane leaves old call
        assertNull(nav.active()); // does not create the new connection
    }
}
