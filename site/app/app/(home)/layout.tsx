import { Nav } from '@/components/landing/nav';
import { Footer } from '@/components/landing/more';
import '@/components/landing/landing.css';

export default function SiteLayout({ children }: { children: React.ReactNode }) {
  return (
    <div className="f-lp">
      <a href="#main" className="f-skip">
        Skip to content
      </a>
      <Nav />
      {children}
      <Footer />
    </div>
  );
}
