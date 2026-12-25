package app.takt.mobile;

import org.junit.Test;
import static org.junit.Assert.*;

public class VoiceNavigationTest {
    @Test public void sameCommunityTextAndBackKeepCallAndTicketIdentity(){
        VoiceNavigation n=new VoiceNavigation();
        assertFalse(n.navigate(7,3,"Лобби"));
        VoiceNavigation.Call c=n.begin();assertNotNull(c);
        assertTrue(n.showingCall());assertEquals(3,c.channel);assertEquals("Лобби",c.name);
        assertNull(n.begin()); // Cannot duplicate a join while ticket is pending.
        for(int i=0;i<12;i++){
            assertFalse(n.navigate(7,0,"")); // catalog or another text channel
            assertFalse(n.showingVoice());assertFalse(n.showingCall());
            assertSame(c,n.active());assertTrue(n.isCurrent(c));assertFalse(c.cancelled);
        }
        assertFalse(n.navigate(7,3,"Лобби"));
        assertTrue(n.showingCall());assertSame(c,n.active());
    }
    @Test public void differentVoiceOrCommunityCancelsAndInvalidatesOldCallbacks(){
        VoiceNavigation n=new VoiceNavigation();
        n.navigate(7,3,"first");VoiceNavigation.Call a=n.begin();
        assertTrue(n.navigate(7,4,"second"));assertTrue(a.cancelled);assertFalse(n.isCurrent(a));assertNull(n.active());
        VoiceNavigation.Call b=n.begin();assertNotNull(b);assertFalse(n.isCurrent(a));assertTrue(n.isCurrent(b));
        assertTrue(n.navigate(8,0,""));assertTrue(b.cancelled);assertNull(n.active());assertNull(n.begin());
        n.navigate(8,9,"third");VoiceNavigation.Call c=n.begin();assertTrue(n.navigate(0,0,""));
        assertTrue(c.cancelled);assertFalse(n.isCurrent(c));assertNull(n.begin());
    }
    @Test public void leavePauseSessionExpiryAndNewJoinNeverReviveOldCall(){
        VoiceNavigation n=new VoiceNavigation();
        for(int k=0;k<4;k++){
            n.navigate(7,3,"first");VoiceNavigation.Call c=n.begin();
            n.navigate(7,0,"");
            assertSame(c,n.stop());assertTrue(c.cancelled);assertFalse(n.isCurrent(c));
            assertNull(n.active());assertNull(n.begin());assertNull(n.stop());
            n.navigate(7,3,"first");assertFalse(n.isCurrent(c));assertNull(n.active());
        }
    }
}
