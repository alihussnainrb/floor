import { source } from '@/lib/source';
import { DocsLayout } from 'fumadocs-ui/layouts/notebook';
import { baseOptions } from '@/lib/layout.shared';
import { guideArt } from './guide-art';
import './docs.css';

export default function Layout({ children }: LayoutProps<'/docs'>) {
  const { nav, ...base } = baseOptions();
  const tree = source.getPageTree();
  const items = tree.children.map((item) => {
    if (item.type !== 'page') return item;
    const { Icon } = guideArt(item.url);
    return { ...item, icon: <Icon size={16} aria-hidden="true" /> };
  });
  return (
    <DocsLayout {...base} nav={{ ...nav, mode: 'top' }} tree={{ ...tree, children: items }}>
      {children}
    </DocsLayout>
  );
}
